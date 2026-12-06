package connector

import (
	"bytes"
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/brf-tech/phgo/go/bridge"
)

// vectorsFile is the connector's shared test vectors, which the PHP and Rust suites read too.
var vectorsFile = filepath.Join("php", "tests", "fixtures", "connector-vectors.json")

type vectorRoute struct {
	ID       string            `json:"id"`
	Order    int               `json:"order"`
	Methods  []string          `json:"methods"`
	Domain   *string           `json:"domain"`
	URI      string            `json:"uri"`
	Wheres   map[string]string `json:"wheres"`
	Fallback bool              `json:"fallback"`
	Scheme   *string           `json:"scheme"`
	Session  bool              `json:"session"`
	Shared   bool              `json:"shared"`
	Compiled struct {
		Regex     string  `json:"regex"`
		HostRegex *string `json:"host_regex"`
		Approx    bool    `json:"approx"`
	} `json:"compiled"`
}

type vectorRequest struct {
	Method      string            `json:"method"`
	Path        string            `json:"path"`
	Host        string            `json:"host"`
	Secure      bool              `json:"secure"`
	Headers     map[string]string `json:"headers"`
	ContentType *string           `json:"content_type"`
	Body        string            `json:"body"`
	Route       json.RawMessage   `json:"route"`
	Connector   *string           `json:"connector"`
	Note        string            `json:"note"`
}

type vectorSigning struct {
	AppKey         string `json:"app_key"`
	PreviousAppKey string `json:"previous_app_key"`
	Nonce          string `json:"nonce"`
	Table          struct {
		Key                  string          `json:"key"`
		Canonical            string          `json:"canonical"`
		Digest               string          `json:"digest"`
		Signature            string          `json:"signature"`
		SignaturePreviousKey string          `json:"signature_previous_key"`
		Signed               json.RawMessage `json:"signed"`
	} `json:"table"`
	Directive map[string]json.RawMessage `json:"directive"`
}

type vectorDirective struct {
	Audience  string `json:"audience"`
	Key       string `json:"key"`
	Status    int    `json:"status"`
	JSON      string `json:"json"`
	Header    string `json:"header"`
	Signature string `json:"signature"`
}

type vectors struct {
	Signing  vectorSigning `json:"signing"`
	Matching struct {
		Routes   []vectorRoute   `json:"routes"`
		Requests []vectorRequest `json:"requests"`
	} `json:"matching"`
}

// loadVectors reads the shared vectors from this checkout (go/ is inside it).
func loadVectors(t *testing.T) vectors {
	t.Helper()
	dir, err := os.Getwd()
	if err != nil {
		t.Fatal(err)
	}
	for {
		if _, err := os.Stat(filepath.Join(dir, vectorsFile)); err == nil {
			break
		}
		parent := filepath.Dir(dir)
		if parent == dir {
			t.Fatalf("no %s above the working directory", vectorsFile)
		}
		dir = parent
	}
	raw, err := os.ReadFile(filepath.Join(dir, vectorsFile))
	if err != nil {
		t.Fatal(err)
	}
	var v vectors
	if err := json.Unmarshal(raw, &v); err != nil {
		t.Fatal(err)
	}

	return v
}

func TestTheTableSignatureMatchesTheVectors(t *testing.T) {
	v := loadVectors(t).Signing
	keys, err := TableKeys(v.AppKey, []string{v.PreviousAppKey})
	if err != nil {
		t.Fatal(err)
	}
	if keys[0].Hex() != v.Table.Key {
		t.Fatalf("the table key is %s, not the vectors' %s", keys[0].Hex(), v.Table.Key)
	}
	document, err := decodeDocument(v.Table.Signed)
	if err != nil {
		t.Fatal(err)
	}
	rest := map[string]any{}
	for k, value := range document {
		if k != "digest" && k != "signature" {
			rest[k] = value
		}
	}
	canonical, err := Canonical(rest)
	if err != nil {
		t.Fatal(err)
	}
	if string(canonical) != v.Table.Canonical {
		t.Fatalf("canonical JSON:\n%s\nvectors:\n%s", canonical, v.Table.Canonical)
	}
	digest, err := Digest(document)
	if err != nil || digest != v.Table.Digest {
		t.Fatalf("digest %s (%v), vectors %s", digest, err, v.Table.Digest)
	}
	if got := keys[0].Sign(TablePayload(digest)); got != v.Table.Signature {
		t.Fatalf("signature %s, vectors %s", got, v.Table.Signature)
	}
	if got := keys[1].Sign(TablePayload(digest)); got != v.Table.SignaturePreviousKey {
		t.Fatalf("the previous key's signature %s, vectors %s", got, v.Table.SignaturePreviousKey)
	}
	if _, err := ParseTable(v.Table.Signed, keys[:1]); err != nil {
		t.Fatalf("the vectors' signed table doesn't parse: %v", err)
	}
	byPrevious := bytes.Replace(v.Table.Signed, []byte(v.Table.Signature), []byte(v.Table.SignaturePreviousKey), 1)
	if _, err := ParseTable(byPrevious, keys); err != nil {
		t.Fatalf("a table signed with APP_PREVIOUS_KEYS doesn't verify with them: %v", err)
	}
	if _, err := ParseTable(byPrevious, keys[:1]); err == nil {
		t.Fatal("a table signed with another key verified")
	}
}

func TestTheDirectiveSignaturesMatchTheVectors(t *testing.T) {
	v := loadVectors(t).Signing
	for name, raw := range v.Directive {
		if name == "context" {
			continue
		}
		var d vectorDirective
		if err := json.Unmarshal(raw, &d); err != nil {
			t.Fatal(err)
		}
		var key bridge.SigningKey
		var err error
		if d.Audience == PHP {
			key, err = bridge.DeriveKey(v.AppKey)
		} else {
			key, err = bridge.PeerKey(v.AppKey, d.Audience)
		}
		if err != nil {
			t.Fatal(err)
		}
		if key.Hex() != d.Key {
			t.Fatalf("%s: the key is %s, not the vectors' %s", name, key.Hex(), d.Key)
		}
		var directive Directive
		if err := json.Unmarshal([]byte(d.JSON), &directive); err != nil {
			t.Fatal(err)
		}
		header, signature, err := SignDirective(key, v.Nonce, d.Status, directive)
		if err != nil {
			t.Fatal(err)
		}
		if header != d.Header || signature != d.Signature {
			t.Fatalf("%s: header %s signature %s, vectors %s %s", name, header, signature, d.Header, d.Signature)
		}
		answer := http.Header{}
		answer.Set(HeaderDirective, d.Header)
		answer.Set(HeaderDirectiveSignature, d.Signature)
		got, err := directiveOf(answer, []bridge.SigningKey{key}, v.Nonce, d.Status)
		if err != nil || got == nil || *got != directive {
			t.Fatalf("%s: read back %+v (%v)", name, got, err)
		}
		for what, other := range map[string]struct {
			nonce  string
			status int
		}{
			"another nonce":  {strings.Repeat("ab", 16), d.Status},
			"another status": {v.Nonce, 200},
		} {
			if _, err := directiveOf(answer, []bridge.SigningKey{key}, other.nonce, other.status); err == nil {
				t.Fatalf("%s: a directive verified for %s", name, what)
			}
		}
		tampered := answer.Clone()
		tampered.Set(HeaderDirective, d.Header+"x")
		if _, err := directiveOf(tampered, []bridge.SigningKey{key}, v.Nonce, d.Status); err == nil {
			t.Fatalf("%s: a changed directive verified", name)
		}
	}
}

// vectorTable is the vectors' routes as a signed table: every route owned by the generated app
// (rust) unless it is approximate.
func vectorTable(t *testing.T, routes []vectorRoute, prefixes []Prefix) *Table {
	t.Helper()
	table := &Table{
		Format:    Format,
		Version:   1,
		Target:    "rust",
		Unmatched: PHP,
		Prefixes:  prefixes,
		Apps: map[string]App{
			PHP:    {Via: ViaForward, URL: "http://127.0.0.1:1"},
			"rust": {Via: ViaUpstream, URL: "http://127.0.0.1:2", Audience: bridge.AudienceRust},
		},
	}
	for _, r := range routes {
		approx := r.Compiled.Approx || r.Shared
		owner := "rust"
		if approx {
			owner = PHP
		}
		table.Routes = append(table.Routes, Route{
			ID: r.ID, Order: r.Order, Methods: r.Methods, Domain: r.Domain, URI: r.URI, Scheme: r.Scheme,
			Regex: r.Compiled.Regex, HostRegex: r.Compiled.HostRegex, Approx: approx, Session: r.Session, Owner: owner,
		})
	}

	return table
}

// bytesPeeker is a whole body in memory.
type bytesPeeker []byte

func (p bytesPeeker) Peek(n int64) ([]byte, bool, error) {
	if int64(len(p)) > n {
		return nil, false, nil
	}

	return p, true, nil
}

func TestTheMatcherDecidesAsTheVectorsSay(t *testing.T) {
	v := loadVectors(t)
	table := vectorTable(t, v.Matching.Routes, nil)
	if err := table.check(); err != nil {
		t.Fatal(err)
	}
	m, err := NewMatcher(table, MatcherOptions{MaxOverrideBody: 1 << 20})
	if err != nil {
		t.Fatal(err)
	}
	for _, r := range v.Matching.Requests {
		header := http.Header{}
		for name, value := range r.Headers {
			header.Set(name, value)
		}
		if r.ContentType != nil {
			header.Set("Content-Type", *r.ContentType)
		}
		d := m.Decide(Request{Method: r.Method, Target: r.Path, Host: r.Host, Secure: r.Secure, Header: header, Body: bytesPeeker(r.Body)})
		got := d.Route
		if d.Owner == PHP && d.Route == "" {
			got = "php:" + d.Fallback
		} else if d.Owner == PHP {
			got = "php-route:" + d.Route
		}
		if r.Connector == nil || got != *r.Connector {
			t.Errorf("%s %s (host %s, %s %q, %s): the connector decides %s (%s), the vectors %v", r.Method, r.Path, r.Host, header.Get("Content-Type"), r.Body, r.Note, got, d.Why, *r.Connector)

			continue
		}
		if !strings.HasPrefix(got, "php:") {
			var route *string
			if err := json.Unmarshal(r.Route, &route); err != nil || route == nil || *route != got {
				t.Errorf("%s %s: the connector names %s, but PHP's router matches %s", r.Method, r.Path, got, r.Route)
			}
		}
	}
}

func TestTheCompiledRegexesCompileInGo(t *testing.T) {
	for _, r := range loadVectors(t).Matching.Routes {
		if _, err := NewMatcher(vectorTable(t, []vectorRoute{r}, nil), MatcherOptions{}); err != nil {
			t.Errorf("%s: %v", r.ID, err)
		}
	}
}
