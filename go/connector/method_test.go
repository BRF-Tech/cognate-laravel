package connector

import (
	"net/http"
	"strings"
	"testing"
)

func TestPHPNamesVariablesAsPhpRegisterVariableDoes(t *testing.T) {
	for in, want := range map[string]struct {
		base  string
		array bool
	}{
		"_method":         {"_method", false},
		".method":         {"_method", false},
		" _method":        {"_method", false},
		" method":         {"method", false},
		"a b.c":           {"a_b_c", false},
		"_method[]":       {"_method", true},
		"x[_method]":      {"x", true},
		"_method\x00rest": {"_method", false},
	} {
		base, array := phpVariableName([]byte(in))
		if base != want.base || array != want.array {
			t.Errorf("%q: %q %v, want %q %v", in, base, array, want.base, want.array)
		}
	}
	if got := string(urlDecode([]byte("a+b%20c%zz%4"))); got != "a b c%zz%4" {
		t.Errorf("urldecode: %q", got)
	}
}

func TestAFormWithTooManyFieldsIsDoubtful(t *testing.T) {
	body := strings.Repeat("a=1&", 5) + "_method=PUT"
	if _, _, doubt := formMethod([]byte(body), 5); doubt == "" {
		t.Fatal("max_input_vars fields weren't doubtful")
	}
	if value, present, doubt := formMethod([]byte(body), 1000); doubt != "" || !present || value != "PUT" {
		t.Fatalf("%v %v %q", value, present, doubt)
	}
}

func TestJSONThatPHPDecodesDifferentlyIsDoubtfulOrEmpty(t *testing.T) {
	deep := strings.Repeat("[", 513) + strings.Repeat("]", 513)
	if _, present, doubt := jsonMethod([]byte(`{"_method":"PUT","x":` + deep + `}`)); present || doubt != "" {
		t.Fatalf("a body deeper than 512 levels: %v %q (PHP decodes nothing)", present, doubt)
	}
	if _, _, doubt := jsonMethod([]byte(`{"_method":"PUT","x":"\ud800"}`)); doubt == "" {
		t.Fatal("a lone surrogate wasn't doubtful")
	}
	if _, present, _ := jsonMethod([]byte("{\"_method\":\"PUT\",\"x\":\"\xff\"}")); present {
		t.Fatal("invalid UTF-8 (PHP decodes nothing) had a _method")
	}
	if _, _, doubt := jsonMethod([]byte(`{"_method":{"a":1}}`)); doubt == "" {
		t.Fatal("an object _method wasn't doubtful")
	}
}

// refusingPeeker fails a test that reads the body.
type refusingPeeker struct{ t *testing.T }

func (p refusingPeeker) Peek(int64) ([]byte, bool, error) {
	p.t.Fatal("the body was read")

	return nil, false, nil
}

func TestAPOSTThatGoesToPHPEitherWayIsntRead(t *testing.T) {
	table := &Table{
		Format: Format, Unmatched: PHP,
		Apps: testApps("unix:///p.sock", "http://127.0.0.1:1"),
		Routes: []Route{
			plainRoute("GET|HEAD things/{thing}", "rust", 0, []string{"GET", "HEAD"}, "(?s)^/things/(?:[^/]+)$"),
			plainRoute("POST uploads", PHP, 1, []string{"POST"}, "(?s)^/uploads$"),
		},
	}
	m, err := NewMatcher(table, MatcherOptions{MaxOverrideBody: 1 << 20})
	if err != nil {
		t.Fatal(err)
	}
	header := http.Header{"Content-Type": {"multipart/form-data; boundary=x"}}
	d := m.Decide(Request{Method: "POST", Target: "/uploads", Host: "example.com", Header: header, Body: refusingPeeker{t}})
	if d.Owner != PHP || d.Fallback != FallbackApprox {
		t.Fatalf("%+v", d)
	}
	big := &body{length: 2 << 20}
	d = m.Decide(Request{Method: "POST", Target: "/things/7", Host: "example.com", Header: header, Body: big})
	if d.Owner != PHP || d.Fallback != FallbackApprox || !strings.Contains(d.Why, "larger") {
		t.Fatalf("a body over the limit: %+v", d)
	}
}

func TestAPathComputedFromTheAppKey(t *testing.T) {
	const id = "POST livewire-@livewire_key@/upload-file"
	table := &Table{
		Format: Format, Unmatched: PHP,
		Apps:   testApps("unix:///p.sock", "http://127.0.0.1:1"),
		Routes: []Route{plainRoute(id, PHP, 0, []string{"POST"}, `(?s)^/livewire\-@livewire_key@/upload\-file$`)},
	}
	m, err := NewMatcher(table, MatcherOptions{AppKey: "base64:c3ludGhldGljLWtleS1mb3ItdGhlLXRlc3QtMDAwMDA="})
	if err != nil {
		t.Fatal(err)
	}
	decide := func(target string) Decision {
		return m.Decide(Request{Method: "POST", Target: target, Host: "example.com", Header: http.Header{}, Body: &body{}})
	}
	if d := decide("/livewire-b457d691/upload-file"); d.Owner != PHP || d.Route != id {
		t.Fatalf("this app's path: %+v", d)
	}
	if d := decide("/livewire-00000000/upload-file"); d.Fallback != FallbackUnmatched {
		t.Fatalf("another app's path: %+v", d)
	}
}

func TestPrefixesGoToPHPFirst(t *testing.T) {
	table := &Table{
		Format: Format, Unmatched: PHP,
		Apps:     testApps("unix:///p.sock", "http://127.0.0.1:1"),
		Prefixes: []Prefix{{Prefix: "/admin", Owner: PHP}, {Prefix: "{livewire}", Owner: PHP}, {Prefix: "/up$", Owner: PHP}},
		Routes:   []Route{plainRoute("GET|HEAD {page}", "rust", 0, []string{"GET", "HEAD"}, "(?s)^/(?:[^/]+)$")},
	}
	m, err := NewMatcher(table, MatcherOptions{AppKey: testAppKey})
	if err != nil {
		t.Fatal(err)
	}
	livewire := strings.TrimPrefix(m.prefixes[1], "/")
	for path, want := range map[string]string{
		"/admin":                   "php:prefix",
		"/admin/users":             "php:prefix",
		"/administrator":           "GET|HEAD {page}",
		"/" + livewire + "/update": "php:prefix",
		"/up":                      "php:prefix",
		"/up/more":                 "php:unmatched",
		"/%61dmin/users":           "php:prefix",
		"/admin%2Fusers":           "php:prefix",
	} {
		d := m.Decide(Request{Method: "GET", Target: path, Host: "example.com", Header: http.Header{}})
		got := d.Route
		if d.Route == "" {
			got = "php:" + d.Fallback
		}
		if got != want {
			t.Errorf("%s: %s (%s), want %s", path, got, d.Why, want)
		}
	}
}
