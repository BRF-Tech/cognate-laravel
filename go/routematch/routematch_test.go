package routematch

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

// vectorsFile is the connector's shared test vectors (php/tests/fixtures/connector-vectors.json):
// their `matching` routes as the table compiler writes them, and the route Laravel's own router
// matches for each request, which the PHP suite checks against Laravel.
var vectorsFile = filepath.Join("php", "tests", "fixtures", "connector-vectors.json")

type vectorRoute struct {
	ID       string   `json:"id"`
	Methods  []string `json:"methods"`
	Scheme   *string  `json:"scheme"`
	Fallback bool     `json:"fallback"`
	Shared   bool     `json:"shared"`
	Compiled struct {
		Regex     string  `json:"regex"`
		HostRegex *string `json:"host_regex"`
		Approx    bool    `json:"approx"`
	} `json:"compiled"`
}

type vectorRequest struct {
	Method  string            `json:"method"`
	Path    string            `json:"path"`
	Host    string            `json:"host"`
	Secure  bool              `json:"secure"`
	Headers map[string]string `json:"headers"`
	Body    string            `json:"body"`
	Route   json.RawMessage   `json:"route"`
	Note    string            `json:"note"`
}

func loadVectors(t *testing.T) ([]vectorRoute, []vectorRequest) {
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
	var v struct {
		Matching struct {
			Routes   []vectorRoute   `json:"routes"`
			Requests []vectorRequest `json:"requests"`
		} `json:"matching"`
	}
	if err := json.Unmarshal(raw, &v); err != nil {
		t.Fatal(err)
	}

	return v.Matching.Routes, v.Matching.Requests
}

func asRoutes(vector []vectorRoute) []Route {
	routes := make([]Route, len(vector))
	for i, r := range vector {
		routes[i] = Route{Methods: r.Methods, Regex: r.Compiled.Regex, Fallback: r.Fallback}
		if r.Compiled.HostRegex != nil {
			routes[i].HostRegex = *r.Compiled.HostRegex
		}
		if r.Scheme != nil {
			routes[i].Scheme = *r.Scheme
		}
	}

	return routes
}

func TestTheCompiledRegexesCompileInGo(t *testing.T) {
	vector, _ := loadVectors(t)
	for i, r := range asRoutes(vector) {
		if _, err := Compile([]Route{r}); err != nil {
			t.Errorf("%s: %v", vector[i].ID, err)
		}
	}
}

// TestFirstSelectsTheRouteLaravelsRouterMatches: every vector request First can read as PHP does
// (an uppercase method that no override changes, a path that starts with one /, no #, not under
// the front controller) gets the route Laravel's router matches, or none. Routes the compiler
// marks approximate, or that share a method, domain and URI (PHP keeps the last of those), are
// where PHP decides, so the requests that reach them are left out.
func TestFirstSelectsTheRouteLaravelsRouterMatches(t *testing.T) {
	vector, requests := loadVectors(t)
	routes, err := Compile(asRoutes(vector))
	if err != nil {
		t.Fatal(err)
	}
	doubtful := func(id string) bool {
		for _, r := range vector {
			if r.ID == id {
				return r.Compiled.Approx || r.Shared
			}
		}

		return false
	}
	checked := 0
	for _, r := range requests {
		rawPath, _, _ := strings.Cut(r.Path, "?")
		// A POST with a header, a query or a body may be overridden (_method, and names PHP reads
		// as _method): the method the router uses is the connector's to read.
		overridden := len(r.Headers) > 0 || strings.Contains(r.Path, "?") || r.Body != ""
		if r.Route == nil || r.Method != strings.ToUpper(r.Method) || (r.Method == "POST" && overridden) ||
			strings.Contains(r.Path, "#") || !strings.HasPrefix(rawPath, "/") || strings.HasPrefix(rawPath, "//") ||
			strings.HasPrefix(rawPath, "/index.php") {
			continue
		}
		var want *string
		if err := json.Unmarshal(r.Route, &want); err != nil {
			t.Fatal(err)
		}
		if want != nil && doubtful(*want) {
			continue
		}
		path, ok := Normalize(rawPath)
		got := ""
		if ok {
			if i := routes.First(r.Method, path, getHost(r.Host), r.Secure); i >= 0 {
				got = vector[i].ID
			}
		}
		if got != "" && doubtful(got) {
			continue
		}
		checked++
		if (want == nil && got != "") || (want != nil && got != *want) {
			t.Errorf("%s %s (host %s, secure %v, %s): First selects %q, Laravel's router %s", r.Method, r.Path, r.Host, r.Secure, r.Note, got, r.Route)
		}
	}
	if checked < 20 {
		t.Errorf("only %d vector requests checked", checked)
	}
}

// getHost is the host as Symfony's getHost() returns it: without a final ":<digits>", lowercased.
func getHost(host string) string {
	if i := strings.LastIndexByte(host, ':'); i >= 0 && host[i+1:] != "" && strings.Trim(host[i+1:], "0123456789") == "" {
		host = host[:i]
	}

	return strings.ToLower(host)
}

func TestNormalizeIsWhatTheUriValidatorMatches(t *testing.T) {
	for raw, want := range map[string]string{
		"/":               "/",
		"///":             "/",
		"/things/":        "/things",
		"/things//":       "/things",
		"/a%2F":           "/a/",
		"/caf%C3%A9":      "/café",
		"/50%":            "/50%",
		"/a%2x":           "/a%2x",
		"/a+b":            "/a+b",
		"/notes%E2%80%A8": "/notes ",
	} {
		if got, ok := Normalize(raw); !ok || got != want {
			t.Errorf("Normalize(%q) = %q, %v; want %q", raw, got, ok, want)
		}
	}
	if _, ok := Normalize("/%FF"); ok {
		t.Error("a path that isn't UTF-8 once decoded matches")
	}
}

func compile(t *testing.T, routes ...Route) *Routes {
	t.Helper()
	rs, err := Compile(routes)
	if err != nil {
		t.Fatal(err)
	}

	return rs
}

func TestFirstKeepsPHPsOrderSchemeHostAndFallback(t *testing.T) {
	get := []string{"GET", "HEAD"}
	rs := compile(t,
		Route{Methods: get, Regex: `(?s)^/(?:.*)$`, Fallback: true},
		Route{Methods: get, Regex: `(?s)^/users/(?:[0-9]+)$`},
		Route{Methods: get, Regex: `(?s)^/users/(?:[^/]+)$`},
		Route{Methods: get, Regex: `(?s)^/secure$`, Scheme: "https"},
		Route{Methods: get, Regex: `(?s)^/plain$`, Scheme: "http"},
		Route{Methods: get, Regex: `(?s)^/dashboard$`, HostRegex: `(?is)^(?:[^\.]+)\.example\.com$`},
	)
	for _, c := range []struct {
		method, path, host string
		secure             bool
		want               int
	}{
		{"GET", "/users/7", "example.com", false, 1},
		{"HEAD", "/users/ada", "example.com", false, 2},
		{"POST", "/users/7", "example.com", false, -1},
		{"GET", "/secure", "example.com", true, 3},
		{"GET", "/secure", "example.com", false, 0},
		{"GET", "/plain", "example.com", false, 4},
		{"GET", "/plain", "example.com", true, 0},
		{"GET", "/dashboard", "acme.example.com", false, 5},
		{"GET", "/dashboard", "example.com", false, 0},
		{"GET", "/nowhere", "example.com", false, 0},
	} {
		if got := rs.First(c.method, c.path, c.host, c.secure); got != c.want {
			t.Errorf("First(%s %s, %s, %v) = %d, want %d", c.method, c.path, c.host, c.secure, got, c.want)
		}
	}
	if got := rs.Methods(); !slices.Equal(got, get) {
		t.Errorf("Methods() = %v", got)
	}
}

func TestAlternatesAreTheOtherVerbsInRouterOrder(t *testing.T) {
	thing := `(?s)^/things/(?:[^/]+)$`
	rs := compile(t,
		Route{Methods: []string{"GET", "HEAD"}, Regex: thing},
		Route{Methods: []string{"POST"}, Regex: `(?s)^/things$`},
		Route{Methods: []string{"PUT", "PATCH"}, Regex: thing},
		Route{Methods: []string{"QUERY"}, Regex: thing},
		Route{Methods: []string{"DELETE"}, Regex: thing},
		Route{Methods: []string{"GET", "HEAD"}, Regex: `(?s)^/secure$`, Scheme: "https"},
	)
	for _, c := range []struct {
		method, path string
		secure       bool
		want         []string
	}{
		// Router::$verbs order, whatever the order the routes were registered in.
		{"POST", "/things/1", false, []string{"GET", "HEAD", "PUT", "PATCH", "DELETE", "QUERY"}},
		{"OPTIONS", "/things/1", false, []string{"GET", "HEAD", "PUT", "PATCH", "DELETE", "QUERY"}},
		// The request's own method is left out, even where it matches.
		{"GET", "/things/1", false, []string{"HEAD", "PUT", "PATCH", "DELETE", "QUERY"}},
		{"GET", "/things", false, []string{"POST"}},
		{"GET", "/nowhere", false, nil},
		// The scheme counts.
		{"POST", "/secure", false, nil},
		{"POST", "/secure", true, []string{"GET", "HEAD"}},
	} {
		if got := rs.Alternates(c.method, c.path, "example.com", c.secure); !slices.Equal(got, c.want) {
			t.Errorf("Alternates(%s %s, %v) = %v, want %v", c.method, c.path, c.secure, got, c.want)
		}
	}

	// A fallback route counts: a POST no route takes is 405 with GET and HEAD.
	withFallback := compile(t, Route{Methods: []string{"GET", "HEAD"}, Regex: `(?s)^/(?:.*)$`, Fallback: true})
	if got := withFallback.Alternates("POST", "/nowhere", "example.com", false); !slices.Equal(got, []string{"GET", "HEAD"}) {
		t.Errorf("with a fallback route: %v", got)
	}
}

func TestARegexThatDoesntCompileNamesItsRoute(t *testing.T) {
	_, err := Compile([]Route{{Methods: []string{"GET"}, Regex: `^/a$`}, {Methods: []string{"GET"}, Regex: `^/b$`, HostRegex: `(`}})
	var bad *RegexError
	if !errors.As(err, &bad) || bad.Index != 1 || !bad.Host {
		t.Fatalf("got %v", err)
	}
}
