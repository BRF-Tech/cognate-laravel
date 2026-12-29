package bridge

import (
	"bufio"
	"bytes"
	"cmp"
	"context"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"testing/iotest"
)

type guardFields struct {
	ID         string
	Fields     [][2]string
	Keep, Drop []string
	Expect     int
}

type guardVectors struct {
	Requests []struct {
		ID, Method, Target, TargetHex, Type, Encoding, Body, Hex string
		Only                                                     []string
		Expect                                                   int
	}
	Hosts []struct {
		ID, Host string
		Expect   int
	}
	Transfer []struct {
		ID     string
		Coding []string
		Expect int
	}
	Policies []struct {
		guardFields
		Method, Target, Host, Policy, Type, Body, Tail, Hex string
		Size                                                int
		Chunked                                             bool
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
			c := s.client(t, func(cfg *Config) {
				cfg.Forward = []string{"/panel"}
				cfg.ForwardGuard.Raw = []string{}
			})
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
					if v.TargetHex != "" {
						raw, err := hex.DecodeString(v.TargetHex)
						if err != nil {
							t.Fatal(err)
						}
						v.Target = string(raw)
					}
					r := browser(v.Method, "/", bytes.NewReader(data))
					r.RequestURI = v.Target
					if v.Expect == 0 {
						r = browser(v.Method, v.Target, bytes.NewReader(data))
					}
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

func TestAListInTwoFieldsReachesPHPInOne(t *testing.T) {
	s := newStandin(t, false)
	c := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/panel"} })
	r := browser("GET", "/panel/echo", nil)
	r.Header["If-None-Match"] = []string{`"a"`, `W/"b"`}
	r.Header["Cookie"] = []string{"a=1", "b=2"}
	answer, err := c.Forward(t.Context(), r, visitor)
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()
	sent := s.seen()[0].Header
	if got := sent["If-None-Match"]; !slices.Equal(got, []string{`"a", W/"b"`}) {
		t.Errorf("If-None-Match: %q", got)
	}
	if got := sent["Cookie"]; strings.Join(got, "; ") != "a=1; b=2" {
		t.Errorf("Cookie: %q", got)
	}
}

func TestPHPRequestGuardHosts(t *testing.T) {
	s := newStandin(t, false)
	c := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/panel"} })
	for _, v := range readGuardVectors(t).Hosts {
		t.Run(v.ID, func(t *testing.T) {
			before := len(s.seen())
			r := browser("GET", "/panel/echo", nil)
			r.Host = v.Host
			answer, err := c.Forward(t.Context(), r, ClientInfo{IP: visitor.IP, Host: v.Host})
			if answer != nil {
				answer.Body.Close()
			}
			if sent := len(s.seen()) - before; v.Expect == 0 && (err != nil || sent != 1) || v.Expect != 0 && (!isRefused(err, v.Expect) || sent != 0) {
				t.Errorf("want %d, got %v and %d forwards", v.Expect, err, sent)
			}
		})
	}
	// A proxy in front may name its upstream in the field and the client's host elsewhere.
	r := browser("GET", "/panel/echo", nil)
	r.Host = "php_app"
	answer, err := c.Forward(t.Context(), r, visitor)
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()
}

// The codings of a request's body as they come over the network: net/http's server refuses most
// before a handler sees the request.
func TestPHPRequestGuardTransferCodings(t *testing.T) {
	s := newStandin(t, false)
	c := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/panel"} })
	front := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		answer, err := c.Forward(r.Context(), r, visitor)
		if refused, ok := errors.AsType[*RefusedError](err); ok {
			w.WriteHeader(refused.Status)
		} else if err != nil {
			w.WriteHeader(http.StatusBadGateway)
		} else {
			answer.Body.Close()
		}
	}))
	defer front.Close()
	for _, v := range readGuardVectors(t).Transfer {
		t.Run(v.ID, func(t *testing.T) {
			before := len(s.seen())
			conn, err := net.Dial("tcp", front.Listener.Addr().String())
			if err != nil {
				t.Fatal(err)
			}
			defer conn.Close()
			head := "POST /panel/echo HTTP/1.1\r\nHost: a.example\r\nConnection: close\r\nContent-Type: application/json\r\n"
			for _, coding := range v.Coding {
				head += "Transfer-Encoding: " + coding + "\r\n"
			}
			if _, err := io.WriteString(conn, head+"\r\n2\r\n{}\r\n0\r\n\r\n"); err != nil {
				t.Fatal(err)
			}
			response, err := http.ReadResponse(bufio.NewReader(conn), nil)
			if err != nil {
				t.Fatal(err)
			}
			response.Body.Close()
			want, forwards := v.Expect, 0
			if want == 0 {
				want, forwards = 200, 1
			}
			if sent := len(s.seen()) - before; response.StatusCode != want || sent != forwards {
				t.Errorf("want %d, got %d and %d forwards", want, response.StatusCode, sent)
			}
		})
	}
}

func TestAMethodThatARouteNamesReachesPHP(t *testing.T) {
	s := newStandin(t, false)
	c := s.client(t, func(cfg *Config) {
		cfg.Forward = []string{"/panel"}
		cfg.ForwardGuard.Embedded = `{"routes":[{"id":"REPORT panel/echo","methods":["REPORT"],"regex":"^/panel/echo$"}]}`
	})
	answer, err := c.Forward(t.Context(), browser("REPORT", "/panel/echo", nil), visitor)
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()
	if _, err := c.Forward(t.Context(), browser("PURGE", "/panel/echo", nil), visitor); !isRefused(err, 405) {
		t.Errorf("want 405, got %v", err)
	}
}

func TestPHPRequestGuardLimits(t *testing.T) {
	s := newStandin(t, false)
	c := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/panel"} })
	for _, v := range readGuardVectors(t).Limits {
		if v.Kind == "upload" || v.Kind == "fields" {
			t.Run(v.ID, func(t *testing.T) {
				head := "--Box\r\nContent-Disposition: form-data; name=\"field\""
				if v.Kind == "upload" {
					head += "; filename=\"a\""
				}
				head += "\r\n\r\n"
				tail := "\r\n--Box--\r\n"
				src := io.MultiReader(strings.NewReader(head), io.LimitReader(zeroPayload{}, int64(v.Bytes-len(head)-len(tail))), strings.NewReader(tail))
				sent, n, err := spool(t.Context(), src, -1, 64<<20, 2<<20, "Box", v.Kind == "upload")
				if sent != nil {
					defer sent.Close()
				}
				if v.Expect == 0 {
					if err != nil || n == nil || *n != int64(v.Bytes) {
						t.Fatal("multipart at limit")
					}
				} else if !isRefused(err, v.Expect) {
					t.Errorf("want %d, got %T", v.Expect, err)
				}
			})
			continue
		}
		t.Run(v.ID, func(t *testing.T) {
			var body, media string
			switch v.Kind {
			case "headerValue":
			case "json":
				body, media = "\""+strings.Repeat("a", v.Bytes-2)+"\"", "application/json"
			case "partHeader":
				head, tail := "Content-Disposition: form-data; name=\"", "\"\r\n"
				body = "--Box\r\n" + head + strings.Repeat("a", v.Bytes-len(head)-len(tail)) + tail + "\r\nx\r\n--Box--\r\n"
				media = "multipart/form-data; boundary=Box"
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

type zeroPayload struct{}

func (zeroPayload) Read(p []byte) (int, error) { clear(p); return len(p), nil }

func TestForwardPermissions(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("TMPDIR", dir)
	cases := readGuardVectors(t)
	if len(cases.Policies) == 0 {
		t.Fatal("no guard policies")
	}
	for _, v := range cases.Policies {
		t.Run(v.ID, func(t *testing.T) {
			s := newStandin(t, false)
			c := s.client(t, func(cfg *Config) {
				cfg.Forward = []string{"/"}
				g := &cfg.ForwardGuard
				switch v.Policy {
				case "missing":
					// No policy file or manual body grants.
				case "upload":
					g.Uploads = []string{"POST /panel/upload", "POST app.example.com/panel/domain", "POST /livewire-12345678/upload-file"}
				case "raw":
					g.Raw = []string{"POST /panel/hook"}
				case "extra":
					g.Headers = []string{"X-App-Region", "X-Hook-Signature", "X-Forwarded-For", "X-Cognate-Example"}
				case "disabled":
					g.Disabled = true
				case "depth-one":
					g.JSONDepth = 1
				case "one-byte":
					g.FormMaxBody = 1
				default:
					t.Fatalf("unknown policy %s", v.Policy)
				}
			})
			data := []byte(v.Body + strings.Repeat("a", max(0, v.Size-len(v.Body)-len(v.Tail))) + v.Tail)
			if v.Hex != "" {
				var err error
				data, err = hex.DecodeString(v.Hex)
				if err != nil {
					t.Fatal(err)
				}
			}
			r := browser(v.Method, v.Target, bytes.NewReader(data))
			r.Header = v.header()
			if v.Type != "" {
				r.Header.Set("Content-Type", v.Type)
			}
			if v.Chunked {
				r.Body = io.NopCloser(iotest.OneByteReader(r.Body))
				r.ContentLength = -1
				r.TransferEncoding = []string{"chunked"}
			}
			client := visitor
			client.Host = cmp.Or(v.Host, "app.example.com")
			answer, err := c.Forward(t.Context(), r, client)
			if answer != nil {
				answer.Body.Close()
			}
			sent := s.seen()
			if v.Expect == 0 {
				if err != nil || len(sent) != 1 || !bytes.Equal(sent[0].Body, data) {
					t.Fatalf("expected one unchanged forward, got %T", err)
				}
				v.check(t, sent[0].Header)
			} else if !isRefused(err, v.Expect) || len(sent) != 0 {
				t.Errorf("expected %d and no forward, got %T", v.Expect, err)
			}
			if files, e := os.ReadDir(dir); e != nil || len(files) != 0 {
				t.Fatal("upload spool was not released")
			}
		})
	}
}

func TestGeneratedForwardPermissions(t *testing.T) {
	path := filepath.Join(t.TempDir(), "forward-guard.json")
	guard := ForwardGuard{Policy: path, Headers: []string{"X-Local"}}
	if guard.load("") == nil {
		t.Fatal("an explicit policy file must be readable")
	}
	data := []byte(`{"headers":["stripe-signature"],"raw":["POST //hooks.example/events"],"uploads":["POST accounts/{id}/avatar"]}`)
	if err := os.WriteFile(path, data, 0o600); err != nil {
		t.Fatal(err)
	}
	if err := guard.load(""); err != nil {
		t.Fatal(err)
	}
	if !slices.Equal(guard.Headers, []string{"X-Local", "stripe-signature"}) {
		t.Fatal("configured and discovered headers must both survive")
	}
	if !slices.Equal(guard.rawIDs, []string{"POST //hooks.example/events"}) ||
		!slices.Equal(guard.uploadIDs, []string{"POST accounts/{id}/avatar"}) ||
		len(guard.Raw) != 0 || len(guard.Uploads) != 0 {
		t.Fatal("the generated grants changed scope")
	}
}

func TestForwardPermissionForAPathComputedFromTheAppKey(t *testing.T) {
	const id = "POST livewire-@livewire_key@/files"
	guard := ForwardGuard{Embedded: `{"uploads":["` + id + `"],"routes":[{"id":"` + id + `","methods":["POST"],"regex":"^/livewire\\-@livewire_key@/files$"}]}`}
	if err := guard.load("base64:c3ludGhldGljLWtleS1mb3ItdGhlLXRlc3QtMDAwMDA="); err != nil {
		t.Fatal(err)
	}
	for path, want := range map[string]bool{"/livewire-b457d691/files": true, "/livewire-00000000/files": false} {
		if guard.permits(guard.uploadIDs, nil, "", "POST", "example.com", path, path, false) != want {
			t.Errorf("%s: want %v", path, want)
		}
	}
}

func TestForwardPolicyUsesRouterIdentity(t *testing.T) {
	path := filepath.Join(t.TempDir(), "policy.json")
	const id = "POST //{tenant}.example.com/a/{x?}"
	data := []byte(`{"raw":["POST //{tenant}.example.com/a/{x?}"],"routes":[
		{"id":"POST a/reserved","methods":["POST"],"regex":"^/a/reserved$"},
		{"id":"POST //{tenant}.example.com/a/{x?}","methods":["POST"],"regex":"^/a(?:/[^/]+)?$","host_regex":"^[^.]+[.]example[.]com$"}
	]}`)
	if err := os.WriteFile(path, data, 0o600); err != nil {
		t.Fatal(err)
	}
	s := newStandin(t, false)
	c := s.client(t, func(cfg *Config) {
		cfg.Forward = []string{"/a"}
		cfg.ForwardGuard.Policy = path
	})
	for _, tc := range []struct {
		path, host, route string
		pass              bool
	}{
		{"/a", "tenant.example.com", "", true},
		{"/a/one", "tenant.example.com:8443", "", true},
		{"/a", "example.com", "", false},
		{"/a/reserved", "tenant.example.com", "", false},
		{"/a", "tenant.example.com", "POST a", false},
		{"/a", "tenant.example.com", id, true},
	} {
		r := browser("POST", tc.path, strings.NewReader("opaque"))
		who := visitor
		who.Host = tc.host
		var result *Forwarded
		var err error
		if tc.route == "" {
			result, err = c.Forward(context.Background(), r, who)
		} else {
			result, err = c.ForwardRouted(context.Background(), r, who, Routing{Route: tc.route})
		}
		if result != nil {
			result.Body.Close()
		}
		if tc.pass && err != nil || !tc.pass && !isRefused(err, 415) {
			t.Errorf("policy case %+v: %T", tc, err)
		}
	}
}

// The list an app was built with decides, unless a file is named; a file that can't be read stops
// the app. Without any list, files and raw bodies pass as they did before the check.
func TestTheEmbeddedPolicy(t *testing.T) {
	const file = "--Box\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a\"\r\n\r\nx\r\n--Box--\r\n"
	const embedded = `{"uploads":["PUT panel/{id}","POST panel/late"],"routes":[
		{"id":"PUT panel/{id}","methods":["PUT"],"regex":"^/panel/[0-9]+$"},
		{"id":"POST panel/{any}","methods":["POST"],"regex":"^/panel/l.*$","approx":true},
		{"id":"POST panel/late","methods":["POST"],"regex":"^/panel/late$"},
		{"id":"POST panel/{rest}","methods":["POST"],"regex":"^/panel/.*$"}
	]}`
	s := newStandin(t, false)
	empty := filepath.Join(t.TempDir(), "policy.json")
	if err := os.WriteFile(empty, []byte("{}"), 0o600); err != nil {
		t.Fatal(err)
	}
	for _, c := range []struct {
		name, embedded, policy, path, media, body string
		refused                                   int
	}{
		{"a form that names PUT", embedded, "", "/panel/7", "multipart/form-data; boundary=Box", file, 0},
		{"a route after an approximate one", embedded, "", "/panel/late", "multipart/form-data; boundary=Box", file, 0},
		{"another route", embedded, "", "/panel/other", "multipart/form-data; boundary=Box", file, 415},
		{"a raw body", embedded, "", "/panel/7", "text/plain", "a", 415},
		{"a file in its place", embedded, empty, "/panel/7", "multipart/form-data; boundary=Box", file, 415},
		{"no list, a file", "", "", "/panel/7", "multipart/form-data; boundary=Box", file, 0},
		{"no list, a raw body", "", "", "/panel/7", "text/plain", "a", 0},
		{"no list, bad JSON", "", "", "/panel/7", "application/json", "{", 400},
	} {
		t.Run(c.name, func(t *testing.T) {
			client := s.client(t, func(cfg *Config) {
				cfg.Forward = []string{"/panel"}
				cfg.ForwardGuard.Policy = c.policy
				*cfg = cfg.ForwardingPolicy(c.embedded)
			})
			before := len(s.seen())
			r := browser("POST", c.path, strings.NewReader(c.body))
			r.Header.Set("Content-Type", c.media)
			r.Header.Set("X-Unlisted", "1")
			answer, err := client.Forward(t.Context(), r, visitor)
			if answer != nil {
				answer.Body.Close()
			}
			sent := s.seen()[before:]
			if c.refused != 0 {
				if !isRefused(err, c.refused) || len(sent) != 0 {
					t.Fatalf("%v and %d forwards", err, len(sent))
				}

				return
			}
			if err != nil || len(sent) != 1 || string(sent[0].Body) != c.body || sent[0].Header.Get("X-Unlisted") != "" {
				t.Fatalf("%v and %d forwards", err, len(sent))
			}
		})
	}

	lost := filepath.Join(t.TempDir(), "lost.json")
	guard := ForwardGuard{Policy: lost, Embedded: embedded}
	if err := guard.load(""); err == nil || !strings.Contains(err.Error(), "lost.json") {
		t.Errorf("a file that isn't there: %v", err)
	}
}
