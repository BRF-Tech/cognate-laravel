package apptests

// Laravel's own error pages in a browser: crates/cognate-gen/tests/fixtures/error-pages.json is what
// Laravel answers where a handler stops, where no route matches and where a form has no token
// (error-pages.php writes it).

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"slices"
	"testing"
)

func TestAnErrorPageIsPHPs(t *testing.T) {
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/error-pages.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Method       string `json:"method"`
		Path         string `json:"path"`
		Status       int    `json:"status"`
		ContentType  string `json:"content_type"`
		CacheControl string `json:"cache_control"`
		Body         string `json:"body"`
	}
	if err := json.Unmarshal(text, &cases); err != nil {
		t.Fatal(err)
	}
	var statuses []int
	for _, c := range cases {
		statuses = append(statuses, c.Status)
	}
	if want := []int{403, 403, 404, 419, 500, 200, 419, 404}; !slices.Equal(statuses, want) {
		t.Fatalf("the recorded statuses are %v, want %v", statuses, want)
	}
	app := routesApp(t)
	for _, c := range cases {
		req := httptest.NewRequest(c.Method, c.Path, nil)
		req.Header.Set("Accept", "text/html")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		name := c.Method + " " + c.Path
		if res.Code != c.Status {
			t.Errorf("%s: %d, want %d", name, res.Code, c.Status)
		}
		if got := res.Header().Get("Content-Type"); got != c.ContentType {
			t.Errorf("%s: Content-Type %q, want %q", name, got, c.ContentType)
		}
		if got := res.Header().Get("Cache-Control"); got != c.CacheControl {
			t.Errorf("%s: Cache-Control %q, want %q", name, got, c.CacheControl)
		}
		if got := res.Body.String(); got != c.Body {
			t.Errorf("%s: the page differs from PHP's\n%s\nwant\n%s", name, got, c.Body)
		}
	}
}
