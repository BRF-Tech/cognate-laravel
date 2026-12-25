package apptests

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"reflect"
	"strconv"
	"strings"
	"testing"

	"app/php"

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
		Path, Referer, Before, Sent, Location string
		Status                                int
		Session                               map[string]json.RawMessage
	}
	if err := json.Unmarshal(text, &cases); err != nil {
		t.Fatal(err)
	}
	if len(cases) != 51 {
		t.Fatalf("%d cases", len(cases))
	}
	// Boot twice even when this test runs alone. A repeated exclusion would
	// remove both the literal key and the nested value in the same request.
	routesApp(t)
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
		send := func(path, referer, sent string, cookies []*http.Cookie) *http.Response {
			req := httptest.NewRequest(http.MethodGet, "http://localhost"+path, strings.NewReader(sent))
			req.Header.Set("Accept", "text/html")
			if sent != "" {
				req.Header.Set("Content-Type", "application/json")
			}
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
			cookies = send(c.Before, "", "", nil).Cookies()
		}
		clear(kept)
		res := send(c.Path, c.Referer, c.Sent, cookies)
		if res.StatusCode != c.Status || res.Header.Get("Location") != c.Location || !sameSession(t, kept, c.Session) {
			got := php.JSONEncode(kept, 0)
			want, _ := json.Marshal(c.Session)
			t.Errorf("%s %s after %q, referer %q\n got  %d %s %s\n want %d %s %s", c.Path, c.Sent, c.Before, c.Referer,
				res.StatusCode, res.Header.Get("Location"), got, c.Status, c.Location, want)
		}
	}
}

// sameSession reports whether the session kept the same keys, each with the same value in the same
// order. The order of an error bag's fields is the framework's.
func sameSession(t *testing.T, kept map[string]any, want map[string]json.RawMessage) bool {
	t.Helper()
	if len(kept) != len(want) {
		return false
	}
	for key, value := range kept {
		if key == "errors" {
			text, err := json.Marshal(value)
			if err != nil {
				t.Fatal(err)
			}
			var got, bags any
			if json.Unmarshal(text, &got) != nil || json.Unmarshal(want[key], &bags) != nil || !reflect.DeepEqual(phpArray(got), phpArray(bags)) {
				return false
			}
			continue
		}
		decoded, err := php.DecodeJSON(string(want[key]))
		if err != nil {
			return false
		}
		// A list and the array of its indexes are one PHP array.
		if php.JSONEncode(value, php.JSONForceObject) != php.JSONEncode(decoded, php.JSONForceObject) {
			return false
		}
	}

	return true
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
				kept[key], _ = php.SessionValue(r, key)
			}
		}
		if bags := r.Session().ErrorBags(); len(bags) > 0 {
			kept["errors"] = bags
		}

		return res
	})
}
