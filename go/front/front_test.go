package front

import (
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

const post = "(?s)^/posts/(?:[^/]+)$"

var routes = []Route{
	{ID: "GET|HEAD posts", Methods: []string{"GET", "HEAD"}, Regex: "(?s)^/posts$"},
	{ID: "POST posts", Methods: []string{"POST"}, Regex: "(?s)^/posts$", PHP: true},
	{ID: "PUT posts/{post}", Methods: []string{"PUT"}, Regex: post, PHP: true},
	{ID: "DELETE posts/{post}", Methods: []string{"DELETE"}, Regex: post},
	{ID: "GET|HEAD keys", Methods: []string{"GET", "HEAD"}, Regex: "(?s)^/keys$", PHP: true},
	{ID: "POST notes", Methods: []string{"POST"}, Regex: "(?s)^/notes$", LookedAt: true},
	{ID: "GET|HEAD //a.example.com/door", Methods: []string{"GET", "HEAD"}, Regex: "(?s)^/door$", HostRegex: `(?is)^a\.example\.com$`, PHP: true},
}

func TestAPathComputedFromTheAppKey(t *testing.T) {
	const key = "base64:c3ludGhldGljLWtleS1mb3ItdGhlLXRlc3QtMDAwMDA="
	rs, err := New([]Route{
		{ID: "POST livewire-@livewire_key@/upload-file", Methods: []string{"POST"}, Regex: `(?s)^/livewire\-@livewire_key@/upload\-file$`, PHP: true},
	}, key)
	if err != nil {
		t.Fatal(err)
	}
	for target, want := range map[string]Choice{
		"/livewire-b457d691/upload-file": {Route: "POST livewire-@livewire_key@/upload-file"},
		"/livewire-00000000/upload-file": {},
	} {
		if got := rs.Choose(httptest.NewRequest("POST", target, nil), "example.com", false); got != want {
			t.Errorf("%s: %+v, want %+v", target, got, want)
		}
	}
}

func TestOnePathHasTwoOwners(t *testing.T) {
	rs, err := New(routes, "")
	if err != nil {
		t.Fatal(err)
	}
	large := strings.Repeat("a", overrideBody+100)
	for _, c := range []struct {
		method, target, form string
		want                 Choice
	}{
		{"GET", "/posts?page=2", "", Choice{}},
		{"HEAD", "/posts", "", Choice{}},
		{"POST", "/posts", "", Choice{Route: "POST posts"}},
		{"POST", "/posts/", "title=a", Choice{Route: "POST posts"}},
		{"DELETE", "/posts/7", "", Choice{}},
		{"PUT", "/posts/7", "", Choice{Route: "PUT posts/{post}"}},
		{"POST", "/posts/7", "_method=PUT", Choice{Route: "PUT posts/{post}"}},
		{"POST", "/posts/7", "_method=DELETE", Choice{}},
		{"POST", "/posts/7", large, Choice{Router: "approx"}},
		// The app answers its own 405, 404 and OPTIONS. PHP does for a path of its own.
		{"PATCH", "/posts", "", Choice{}},
		{"GET", "/nothing", "", Choice{}},
		{"GET", "/keys", "", Choice{Route: "GET|HEAD keys"}},
		{"DELETE", "/keys", "", Choice{Router: "unmatched"}},
		{"OPTIONS", "/keys", "", Choice{Router: "unmatched"}},
		{"GET", "/door", "", Choice{}},
		// The app's own, whose input it looks at first.
		{"POST", "/notes", "a=1", Choice{Own: "POST notes"}},
		{"GET", "/notes", "", Choice{}},
		// Refused before PHP, also where the route is the app's.
		{"GET", "/nothing/%ff", "", Choice{Router: "approx"}},
		{"GET", "/posts/%c0%af", "", Choice{Router: "approx"}},
		{"GET", "http://other.example/posts", "", Choice{Router: "approx"}},
	} {
		for _, chunked := range []bool{false, true} {
			r := httptest.NewRequest(c.method, c.target, strings.NewReader(c.form))
			if c.form != "" {
				r.Header.Set("Content-Type", "application/x-www-form-urlencoded")
			}
			if chunked {
				r.ContentLength = -1
			}
			name := c.method + " " + c.target
			if got := rs.Choose(r, "localhost:8000", false); got != c.want || got.PHP() != (c.want != Choice{} && c.want.Own == "") {
				t.Errorf("%s: %+v, not %+v", name, got, c.want)
			}
			if sent, err := io.ReadAll(r.Body); err != nil || string(sent) != c.form {
				t.Errorf("%s: %d bytes of the body are left, not %d (%v)", name, len(sent), len(c.form), err)
			}
		}
	}

	door := httptest.NewRequest(http.MethodGet, "/door", nil)
	if got := rs.Choose(door, "A.example.com:8000", true); got.Route != "GET|HEAD //a.example.com/door" {
		t.Errorf("the domain route: %+v", got)
	}
}

func TestABodyLookedAtStaysWhole(t *testing.T) {
	for _, size := range []int{0, overrideBody, overrideBody + 1} {
		r := httptest.NewRequest(http.MethodPost, "/notes", strings.NewReader(strings.Repeat("a", size)))
		r.ContentLength = -1
		body, whole := Body(r)
		if whole != (size <= overrideBody) || whole && len(body) != size {
			t.Errorf("%d bytes: %d read, whole %v", size, len(body), whole)
		}
		if sent, err := io.ReadAll(r.Body); err != nil || len(sent) != size {
			t.Errorf("%d bytes: %d are left (%v)", size, len(sent), err)
		}
	}
}

func TestARegexThatDoesntCompileIsAnError(t *testing.T) {
	if _, err := New([]Route{{ID: "GET a", Methods: []string{"GET"}, Regex: "("}}, ""); err == nil {
		t.Error("no error")
	}
}
