package bridge

import (
	"bytes"
	"context"
	"encoding/hex"
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

type guardFields struct {
	ID         string
	Fields     [][2]string
	Keep, Drop []string
	Expect     int
}

type guardVectors struct {
	Requests []struct {
		ID, Method, Target, Type, Encoding, Body, Hex string
		Expect                                        int
	}
	Headers, Responses []guardFields
	Limits             []struct {
		ID, Kind      string
		Bytes, Expect int
	}
}

func readGuardVectors(t *testing.T) guardVectors {
	t.Helper()
	root := os.Getenv("COGNATE_FIXTURES_DIR")
	if root == "" {
		root = repositoryDir(filepath.Join("php", "tests", "fixtures", "bridge-vectors.json"))
	}
	if root == "" {
		t.Skip("the request vectors require a Cognate checkout")
	}
	raw, err := os.ReadFile(filepath.Join(root, "tools", "vectors", "php-request-guard.json"))
	if err != nil {
		t.Fatal(err)
	}
	var cases guardVectors
	if err := json.Unmarshal(raw, &cases); err != nil {
		t.Fatal(err)
	}
	if len(cases.Requests) == 0 || len(cases.Headers) == 0 || len(cases.Responses) == 0 || len(cases.Limits) == 0 {
		t.Fatal("empty request guard vectors")
	}
	return cases
}

func (v guardFields) header() http.Header {
	h := http.Header{}
	for _, p := range v.Fields {
		h.Add(p[0], p[1])
	}
	return h
}

func (v guardFields) check(t *testing.T, got http.Header) {
	t.Helper()
	for _, name := range v.Drop {
		if len(got.Values(name)) != 0 {
			t.Errorf("unexpected header %s", name)
		}
	}
	want := v.header()
	for _, name := range v.Keep {
		if !slices.Equal(want.Values(name), got.Values(name)) {
			t.Errorf("changed header %s", name)
		}
	}
}

// Use the real signing and transport paths. A local refusal must leave the
// stand-in's request counter untouched, even when the connector owns routing.
func TestPHPRequestGuard(t *testing.T) {
	cases := readGuardVectors(t)
	for _, mode := range []string{"direct", "routed"} {
		t.Run(mode, func(t *testing.T) {
			s := newStandin(t, false)
			c := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/panel"} })
			check := func(t *testing.T, r *http.Request, want int, body []byte) http.Header {
				t.Helper()
				before := len(s.seen())
				var answer *Forwarded
				var err error
				if mode == "routed" {
					answer, err = c.ForwardRouted(context.Background(), r, visitor, Routing{Fallback: "prefix"})
				} else {
					answer, err = c.Forward(context.Background(), r, visitor)
				}
				if answer != nil {
					answer.Body.Close()
				}
				sent := s.seen()[before:]
				if want != 0 {
					if !isRefused(err, want) || len(sent) != 0 {
						t.Errorf("want local %d, got %T and %d forwards", want, err, len(sent))
					}
					return nil
				}
				if err != nil || answer == nil || answer.Status != 200 || len(sent) != 1 {
					t.Fatalf("expected a single successful forward, got %T and %d forwards", err, len(sent))
				}
				if !bytes.Equal(body, sent[0].Body) || sent[0].Target != r.URL.RequestURI() || sent[0].Method != r.Method {
					t.Error("changed request bytes, target or method")
				}
				return sent[0].Header
			}
			for _, v := range cases.Requests {
				t.Run(v.ID, func(t *testing.T) {
					data := []byte(v.Body)
					if v.Hex != "" {
						raw, err := hex.DecodeString(v.Hex)
						if err != nil {
							t.Fatal(err)
						}
						data = raw
					}
					r := browser(v.Method, v.Target, bytes.NewReader(data))
					if v.Type != "" {
						r.Header.Set("Content-Type", v.Type)
					}
					if v.Encoding != "" {
						r.Header.Set("Content-Encoding", v.Encoding)
					}
					check(t, r, v.Expect, data)
				})
			}
			for _, v := range cases.Headers {
				t.Run(v.ID, func(t *testing.T) {
					r := browser("POST", "/panel/echo", nil)
					r.Header = v.header()
					got := check(t, r, v.Expect, nil)
					if v.Expect == 0 {
						v.check(t, got)
					}
				})
			}
		})
	}
	for _, v := range cases.Responses {
		t.Run(v.ID, func(t *testing.T) { v.check(t, ResponseHeaders(v.header())) })
	}
}

func TestPHPRequestGuardLimits(t *testing.T) {
	s := newStandin(t, false)
	c := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/panel"} })
	for _, v := range readGuardVectors(t).Limits {
		if v.Kind == "upload" {
			continue
		} // Requires the explicit upload policy.
		t.Run(v.ID, func(t *testing.T) {
			var body, media string
			switch v.Kind {
			case "headerValue":
			case "json":
				body, media = "\""+strings.Repeat("a", v.Bytes-2)+"\"", "application/json"
			case "form":
				body, media = "a="+strings.Repeat("a", v.Bytes-2), "application/x-www-form-urlencoded"
			default:
				t.Fatal("unknown limit")
			}
			r := browser("POST", "/panel/echo", strings.NewReader(body))
			if media != "" {
				r.Header.Set("Content-Type", media)
			} else {
				r.Header.Set("Accept", strings.Repeat("a", v.Bytes))
			}
			before := len(s.seen())
			answer, err := c.Forward(context.Background(), r, visitor)
			if answer != nil {
				answer.Body.Close()
			}
			sent := s.seen()[before:]
			if v.Expect == 0 {
				if err != nil || len(sent) != 1 || string(sent[0].Body) != body || sent[0].Header.Get("Accept") != r.Header.Get("Accept") {
					t.Error("request at limit not preserved")
				}
			} else if !isRefused(err, v.Expect) || len(sent) != 0 {
				t.Errorf("want local %d, got %T and %d forwards", v.Expect, err, len(sent))
			}
		})
	}
}
