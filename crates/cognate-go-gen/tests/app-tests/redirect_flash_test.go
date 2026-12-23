package apptests

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"reflect"
	"strconv"
	"testing"

	laravel "go.laravel.com"
	"go.laravel.com/config"
	"go.laravel.com/web"
)

// TestRedirectFlash checks redirects and what they leave in the session: redirect-flash.json is
// Laravel's own answers to the fixture's controller (redirect-flash.php writes it).
func TestRedirectFlash(t *testing.T) {
	text, err := os.ReadFile("../../../cognate-gen/tests/fixtures/redirect-flash.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Path, Referer, Before, Location string
		Status                          int
		Session                         map[string]any
	}
	if err := json.Unmarshal(text, &cases); err != nil {
		t.Fatal(err)
	}
	if len(cases) != 22 {
		t.Fatalf("%d cases", len(cases))
	}
	kept := map[string]any{}
	app := routesAppWith(t, func(opt *laravel.Options) {
		configured := opt.Middleware
		opt.Middleware = func(m *laravel.Middleware, cfg *config.Config) {
			configured(m, cfg)
			// The last of the group, so it sees the session as the handler left it.
			m.Web.Append(sessionProbe(kept))
		}
	})
	for _, c := range cases {
		send := func(path, referer string, cookies []*http.Cookie) *http.Response {
			req := httptest.NewRequest(http.MethodGet, "http://localhost"+path, nil)
			req.Header.Set("Accept", "text/html")
			if referer != "" {
				req.Header.Set("Referer", referer)
			}
			for _, cookie := range cookies {
				req.AddCookie(cookie)
			}
			rec := httptest.NewRecorder()
			app.ServeHTTP(rec, req)

			return rec.Result()
		}
		var cookies []*http.Cookie
		if c.Before != "" {
			cookies = send(c.Before, "", nil).Cookies()
		}
		clear(kept)
		res := send(c.Path, c.Referer, cookies)
		got, err := json.Marshal(kept)
		if err != nil {
			t.Fatal(err)
		}
		var session map[string]any
		if err := json.Unmarshal(got, &session); err != nil {
			t.Fatal(err)
		}
		if res.StatusCode != c.Status || res.Header.Get("Location") != c.Location || !reflect.DeepEqual(phpArray(session), phpArray(c.Session)) {
			want, _ := json.Marshal(c.Session)
			t.Errorf("%s after %q, referer %q\n got  %d %s %s\n want %d %s %s", c.Path, c.Before, c.Referer,
				res.StatusCode, res.Header.Get("Location"), got, c.Status, c.Location, want)
		}
	}
}

// phpArray has a JSON list as the object of its indexes: both are one PHP array.
func phpArray(v any) any {
	out := map[string]any{}
	switch v := v.(type) {
	case []any:
		for i, item := range v {
			out[strconv.Itoa(i)] = phpArray(item)
		}
	case map[string]any:
		for k, item := range v {
			out[k] = phpArray(item)
		}
	default:
		return v
	}

	return out
}

// sessionProbe copies what a handler left in the session to kept.
func sessionProbe(kept map[string]any) web.Middleware {
	return web.MiddlewareFunc(func(r *web.Request, next web.Next) *web.Response {
		res := next(r)
		for _, key := range []string{"_old_input", "count", "list", "note", "status", "success"} {
			if r.Session().Has(key) || key == "note" && r.Session().Exists(key) {
				kept[key] = r.Session().Get(key)
			}
		}
		if bags := r.Session().ErrorBags(); len(bags) > 0 {
			kept["errors"] = bags
		}

		return res
	})
}
