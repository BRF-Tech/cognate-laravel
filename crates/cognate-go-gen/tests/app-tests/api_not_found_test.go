package apptests

// A path no route has, under /api and elsewhere: PHP looks only at what the request accepts, so a
// browser gets the HTML page under /api too. crates/cognate-gen/tests/fixtures/api-not-found.json is
// Laravel's own answers (api-not-found.php writes it).

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"testing"

	laravel "go.laravel.com"
)

type apiNotFoundCase struct {
	Method       string  `json:"method"`
	Path         string  `json:"path"`
	Accept       *string `json:"accept"`
	Ajax         bool    `json:"ajax"`
	Status       int     `json:"status"`
	ContentType  string  `json:"content_type"`
	CacheControl string  `json:"cache_control"`
	JSON         *string `json:"json"`
}

func (c apiNotFoundCase) send(app *laravel.App, path string) *httptest.ResponseRecorder {
	req := httptest.NewRequest(c.Method, path, nil)
	if c.Accept != nil {
		req.Header.Set("Accept", *c.Accept)
	}
	if c.Ajax {
		req.Header.Set("X-Requested-With", "XMLHttpRequest")
	}
	res := httptest.NewRecorder()
	app.ServeHTTP(res, req)

	return res
}

// The app has no PHP storage routes. Neither default disk should add a
// download or an upload endpoint when Laravel Go configures the app.
func TestOnlyPHPDecidesWhichDisksHaveRoutes(t *testing.T) {
	app := routesApp(t)
	for _, path := range []string{"/storage/example.txt", "/storage/private/local/example.txt"} {
		for _, method := range []string{"GET", "HEAD", "PUT", "OPTIONS"} {
			c := apiNotFoundCase{Method: method}
			if res := c.send(app, path); res.Code != 404 {
				t.Errorf("%s %s returned %d, want 404", method, path, res.Code)
			}
		}
	}
}

func TestAnUnknownAPIPathAnswersAsPHP(t *testing.T) {
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/api-not-found.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []apiNotFoundCase
	if err := json.Unmarshal(text, &cases); err != nil {
		t.Fatal(err)
	}
	if len(cases) != 45 {
		t.Fatalf("%d cases, want 45", len(cases))
	}
	app := routesApp(t)
	for _, c := range cases {
		accept := "none"
		if c.Accept != nil {
			accept = *c.Accept
		}
		name := c.Method + " " + c.Path + " (" + accept + ")"
		res := c.send(app, c.Path)
		// The app's 404 page is the same wherever the path is.
		want := ""
		if c.JSON != nil {
			want = *c.JSON
		} else {
			want = c.send(app, "/elsewhere").Body.String()
		}
		if res.Code != c.Status {
			t.Errorf("%s: %d, want %d", name, res.Code, c.Status)
		}
		if got := res.Header().Get("Content-Type"); got != c.ContentType {
			t.Errorf("%s: Content-Type %q, want %q", name, got, c.ContentType)
		}
		if got := res.Header().Get("Cache-Control"); got != c.CacheControl {
			t.Errorf("%s: Cache-Control %q, want %q", name, got, c.CacheControl)
		}
		if got := res.Body.String(); got != want {
			t.Errorf("%s: body %q, want %q", name, got, want)
		}
	}
}
