package connector

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/brf-tech/cognate-laravel/go/bridge"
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
	Headers struct {
		Replay    []string `json:"replay"`
		Bridge    []string `json:"bridge"`
		Connector []string `json:"connector"`
	} `json:"headers"`
	Signing  vectorSigning `json:"signing"`
	Matching struct {
		Routes   []vectorRoute   `json:"routes"`
		Requests []vectorRequest `json:"requests"`
	} `json:"matching"`
}

// loadVectors reads the shared vectors from this checkout (go/ is inside it).
func loadVectors(t *testing.T) vectors {
	t.Helper()
	raw, err := os.ReadFile(vectorsPath(t))
	if err != nil {
		t.Fatal(err)
	}
	var v vectors
	if err := json.Unmarshal(raw, &v); err != nil {
		t.Fatal(err)
	}

	return v
}

// vectorsPath finds the shared vectors file above the working directory.
func vectorsPath(t *testing.T) string {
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

	return filepath.Join(dir, vectorsFile)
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

// TestEachAppsReroutesVerify: every signed entry of flash_reroute and input_reroute (one per
// peer audience: the generated Rust and Go apps' reroutes) reads back through the connector's
// directive reader, with that audience's key, for its nonce and 409 only, as a reroute to PHP.
func TestEachAppsReroutesVerify(t *testing.T) {
	for name, reason := range map[string]string{"flash_reroute": "flash_pending", "input_reroute": "input"} {
		t.Run(name, func(t *testing.T) { reroutesVerify(t, name, reason) })
	}
}

func reroutesVerify(t *testing.T, name, reason string) {
	t.Helper()
	v := loadVectors(t).Signing
	var list []struct {
		vectorDirective
		Nonce   string `json:"nonce"`
		Refused bool   `json:"refused"`
	}
	if err := json.Unmarshal(v.Directive[name], &list); err != nil {
		t.Fatal(err)
	}
	audiences := map[string]bool{}
	for _, d := range list {
		if d.Refused {
			continue
		}
		audiences[d.Audience] = true
		key, err := bridge.PeerKey(v.AppKey, d.Audience)
		if err != nil || key.Hex() != d.Key {
			t.Fatalf("%s: the key %v", d.Audience, err)
		}
		answer := http.Header{}
		answer.Set(HeaderDirective, d.Header)
		answer.Set(HeaderDirectiveSignature, d.Signature)
		got, err := directiveOf(answer, []bridge.SigningKey{key}, d.Nonce, d.Status)
		if err != nil || got == nil || got.Kind != KindReroute || got.To != PHP || got.Reason != reason {
			t.Fatalf("%s: read back %+v (%v)", d.Audience, got, err)
		}
		if _, err := directiveOf(answer, []bridge.SigningKey{key}, strings.Repeat("ab", 16), d.Status); err == nil {
			t.Fatalf("%s: a reroute verified for another nonce", d.Audience)
		}
		bridgeKey, _ := bridge.DeriveKey(v.AppKey)
		if _, err := directiveOf(answer, []bridge.SigningKey{bridgeKey}, d.Nonce, d.Status); err == nil {
			t.Fatalf("%s: a reroute verified with PHP's key", d.Audience)
		}
	}
	if !audiences[bridge.AudienceGo] || !audiences[bridge.AudienceRust] {
		t.Errorf("the reroutes cover %v", audiences)
	}
}

func TestTheDirectiveSignaturesMatchTheVectors(t *testing.T) {
	v := loadVectors(t).Signing
	for name, raw := range v.Directive {
		if name == "context" || name == "route_mismatch" || strings.HasSuffix(name, "_reroute") {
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

type vectorMismatch struct {
	vectorDirective
	Nonce string `json:"nonce"`
}

// A generated app's route_mismatch, bound to the connector's nonce or to "" when the request
// carried none: what the connector accepts and what it doesn't.
func TestTheRouteMismatchDirectivesMatchTheVectors(t *testing.T) {
	v := loadVectors(t).Signing
	var list []vectorMismatch
	if err := json.Unmarshal(v.Directive["route_mismatch"], &list); err != nil {
		t.Fatal(err)
	}
	if len(list) < 4 {
		t.Fatalf("%d route_mismatch vectors", len(list))
	}
	for i, d := range list {
		key, err := bridge.PeerKey(v.AppKey, d.Audience)
		if err != nil {
			t.Fatal(err)
		}
		if key.Hex() != d.Key {
			t.Fatalf("%d: key %s, vectors %s", i, key.Hex(), d.Key)
		}
		var directive Directive
		if err := json.Unmarshal([]byte(d.JSON), &directive); err != nil {
			t.Fatal(err)
		}
		if directive.Kind != KindError || directive.Code != "route_mismatch" || d.Status != http.StatusConflict {
			t.Fatalf("%d: %+v", i, directive)
		}
		// Both texts are always in the JSON, empty or not.
		var fields map[string]any
		if err := json.Unmarshal([]byte(d.JSON), &fields); err != nil || len(fields) != 5 {
			t.Fatalf("%d: %v (%v)", i, fields, err)
		}
		header, signature := RouteMismatch(key, d.Nonce, directive.Expected, directive.Matched)
		if header != d.Header || signature != d.Signature {
			t.Fatalf("%d: %s %s, vectors %s %s", i, header, signature, d.Header, d.Signature)
		}
		answer := http.Header{}
		answer.Set(HeaderDirective, d.Header)
		answer.Set(HeaderDirectiveSignature, d.Signature)
		if got, err := directiveOf(answer, []bridge.SigningKey{key}, d.Nonce, d.Status); err != nil || got == nil || *got != directive {
			t.Fatalf("%d: read back %+v (%v)", i, got, err)
		}
		// Bound to the nonce: an answer for "" never passes for a fresh request's nonce.
		other := v.Nonce
		if d.Nonce == v.Nonce {
			other = ""
		}
		if _, err := directiveOf(answer, []bridge.SigningKey{key}, other, d.Status); err == nil {
			t.Fatalf("%d: accepted for nonce %q", i, other)
		}
	}
}

type vectorRouteHeader struct {
	ID     string `json:"id"`
	Header string `json:"header"`
}

func TestRouteHeadersMatchTheVectors(t *testing.T) {
	raw, err := os.ReadFile(vectorsPath(t))
	if err != nil {
		t.Fatal(err)
	}
	var v struct {
		Signing struct {
			RouteHeader []vectorRouteHeader `json:"route_header"`
		} `json:"signing"`
	}
	if err := json.Unmarshal(raw, &v); err != nil {
		t.Fatal(err)
	}
	if len(v.Signing.RouteHeader) < 5 {
		t.Fatalf("%d route_header vectors", len(v.Signing.RouteHeader))
	}
	for _, r := range v.Signing.RouteHeader {
		if got := RouteHeader(r.ID); got != r.Header {
			t.Fatalf("%q: %q, vectors %q", r.ID, got, r.Header)
		}
	}
}

// The replay intake's lists are the shared vectors', and only they make a request a replay
// request: a connector header goes on untouched.
func TestOnlyTheReplayAndBridgeHeadersMakeAReplayRequest(t *testing.T) {
	v := loadVectors(t).Headers
	if !slices.Equal(ReplayHeaders, v.Replay) || !slices.Equal(BridgeHeaders, v.Bridge) {
		t.Fatalf("the lists %v %v, the vectors %v %v", ReplayHeaders, BridgeHeaders, v.Replay, v.Bridge)
	}
	intake := &replayIntake{token: strings.Repeat("ab", 32)}
	remote := peer{addr: netip.MustParseAddr("10.0.0.9")}
	for _, name := range v.Connector {
		r := httptest.NewRequest(http.MethodGet, "/", nil)
		r.Header.Set(name, "x")
		if replay, err := intake.take(r, remote); replay != nil || err != nil {
			t.Errorf("%s: %v %v", name, replay, err)
		}
	}
	for _, name := range append(append([]string{}, v.Replay...), v.Bridge...) {
		r := httptest.NewRequest(http.MethodGet, "/", nil)
		r.Header.Set(name, "x")
		if _, err := intake.take(r, remote); err == nil {
			t.Errorf("%s: a replay request from a remote peer was taken", name)
		}
	}
}
