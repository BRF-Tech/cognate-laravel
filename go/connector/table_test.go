package connector

import (
	"bytes"
	"encoding/json"
	"strings"
	"testing"

	"github.com/brf-tech/cognate-laravel/go/bridge"
)

const testAppKey = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="

// compiledTable is what cargo cognate connector-table writes, for the tests.
func compiledTable(t *testing.T, routes []Route, prefixes []Prefix) []byte {
	t.Helper()
	if prefixes == nil {
		prefixes = []Prefix{}
	}
	document := map[string]any{
		"format":    Format,
		"generator": map[string]any{"name": "cognate-gen", "version": "0.0.1"},
		"target":    "rust",
		"prefixes":  prefixes,
		"routes":    routes,
		"unmatched": PHP,
	}
	raw, err := json.Marshal(document)
	if err != nil {
		t.Fatal(err)
	}

	return raw
}

func testApps(phpURL, rustURL string) map[string]App {
	return map[string]App{
		PHP:    {Via: ViaForward, URL: phpURL, Prefix: "_cognate-bridge"},
		"rust": {Via: ViaUpstream, URL: rustURL, Audience: bridge.AudienceRust},
	}
}

func tableKey(t *testing.T) bridge.SigningKey {
	t.Helper()
	keys, err := TableKeys(testAppKey, nil)
	if err != nil {
		t.Fatal(err)
	}

	return keys[0]
}

func plainRoute(id, owner string, order int, methods []string, regex string) Route {
	uri := strings.SplitN(id, " ", 2)[1]

	return Route{ID: id, Order: order, Methods: methods, URI: uri, Regex: regex, Session: true, Owner: owner}
}

func TestASignedTableParsesAndAChangedOneDoesNot(t *testing.T) {
	routes := []Route{plainRoute("GET|HEAD things/{thing}", "rust", 0, []string{"GET", "HEAD"}, "(?s)^/things/(?:[^/]+)$")}
	signed, err := Sign(compiledTable(t, routes, nil), SignOptions{Version: 3, IssuedAt: "2026-12-06T12:00:00Z", Apps: testApps("unix:///run/php.sock", "http://127.0.0.1:8081")}, tableKey(t))
	if err != nil {
		t.Fatal(err)
	}
	table, err := ParseTable(signed, []bridge.SigningKey{tableKey(t)})
	if err != nil {
		t.Fatal(err)
	}
	if table.Version != 3 || table.Routes[0].Owner != "rust" || table.Apps["rust"].Audience != bridge.AudienceRust {
		t.Fatalf("parsed %+v", table)
	}

	changed := bytes.Replace(signed, []byte(`"owner": "rust"`), []byte(`"owner": "php"`), 1)
	if _, err := ParseTable(changed, []bridge.SigningKey{tableKey(t)}); err == nil || !strings.Contains(err.Error(), "digest") {
		t.Fatalf("a changed table: %v", err)
	}
	other, err := TableKeys("base64:ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=", nil)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := ParseTable(signed, other); err == nil || !strings.Contains(err.Error(), "signature") {
		t.Fatalf("a table under another APP_KEY: %v", err)
	}
}

func TestTablesTheConnectorCantRouteByAreRefused(t *testing.T) {
	good := plainRoute("GET|HEAD a", "rust", 0, []string{"GET", "HEAD"}, "(?s)^/a$")
	approx := good
	approx.Approx = true
	unknownOwner := good
	unknownOwner.Owner = "go"
	second := plainRoute("GET|HEAD b", "rust", 0, []string{"GET", "HEAD"}, "(?s)^/b$")
	badScheme := good
	scheme := "ftp"
	badScheme.Scheme = &scheme
	for name, c := range map[string]struct {
		routes []Route
		apps   map[string]App
	}{
		"an approximate route owned by a generated app": {[]Route{approx}, testApps("unix:///p.sock", "http://127.0.0.1:1")},
		"an owner without an app":                       {[]Route{unknownOwner}, testApps("unix:///p.sock", "http://127.0.0.1:1")},
		"routes out of router order":                    {[]Route{good, second}, testApps("unix:///p.sock", "http://127.0.0.1:1")},
		"an unknown scheme":                             {[]Route{badScheme}, testApps("unix:///p.sock", "http://127.0.0.1:1")},
		"no php app":                                    {[]Route{good}, map[string]App{"rust": {Via: ViaUpstream, URL: "http://127.0.0.1:1", Audience: bridge.AudienceRust}}},
		"an upstream without an audience":               {[]Route{good}, map[string]App{PHP: {Via: ViaForward, URL: "unix:///p.sock"}, "rust": {Via: ViaUpstream, URL: "http://127.0.0.1:1"}}},
	} {
		_, err := Sign(compiledTable(t, c.routes, nil), SignOptions{Version: 1, IssuedAt: "x", Apps: c.apps}, tableKey(t))
		if err == nil {
			t.Errorf("%s: signed and parsed", name)
		}
	}

	bad := plainRoute("GET|HEAD a", "rust", 0, []string{"GET", "HEAD"}, "(?s)^/a(?<=x)$")
	signed, err := Sign(compiledTable(t, []Route{bad}, nil), SignOptions{Version: 1, IssuedAt: "x", Apps: testApps("unix:///p.sock", "http://127.0.0.1:1")}, tableKey(t))
	if err != nil {
		t.Fatal(err)
	}
	table, err := ParseTable(signed, []bridge.SigningKey{tableKey(t)})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := NewMatcher(table, MatcherOptions{}); err == nil {
		t.Fatal("a regex Go can't compile was accepted")
	}
}

func TestATableIsOnlyCanonicalUTF8JSONWithIntegers(t *testing.T) {
	if _, err := decodeDocument([]byte("{\"format\":\"\xff\"}")); err == nil {
		t.Fatal("invalid UTF-8 decoded")
	}
	if _, err := Canonical(map[string]any{"version": json.Number("1.5")}); err == nil {
		t.Fatal("a fraction was written")
	}
	if _, err := Canonical(map[string]any{"version": json.Number("1e3")}); err == nil {
		t.Fatal("an exponent was written")
	}
	got, err := Canonical(map[string]any{"b": []any{json.Number("1"), "é/ \t\"\\"}, "a": map[string]any{}})
	if err != nil || string(got) != "{\"a\":{},\"b\":[1,\"é/ \\t\\\"\\\\\"]}" {
		t.Fatalf("canonical %s (%v)", got, err)
	}
	signed, err := Sign(compiledTable(t, nil, nil), SignOptions{Version: 1, IssuedAt: "x", Apps: testApps("unix:///p.sock", "http://127.0.0.1:1")}, tableKey(t))
	if err != nil {
		t.Fatal(err)
	}
	document, err := decodeDocument(signed)
	if err != nil {
		t.Fatal(err)
	}
	document["surprise"] = json.Number("1")
	digest, err := Digest(document)
	if err != nil {
		t.Fatal(err)
	}
	document["digest"] = digest
	document["signature"] = tableKey(t).Sign(TablePayload(digest))
	extra, err := json.Marshal(document)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := ParseTable(extra, []bridge.SigningKey{tableKey(t)}); err == nil || !strings.Contains(err.Error(), "surprise") {
		t.Fatalf("a signed table with an unknown field: %v", err)
	}
}
