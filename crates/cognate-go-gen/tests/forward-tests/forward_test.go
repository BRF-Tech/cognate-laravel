package forwardtests

import (
	"io"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"testing"

	"app/bootstrap"

	"github.com/brf-tech/cognate-laravel/go/bridge"
	laravel "go.laravel.com"
)

const appKey = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="

// The page PHP's RedirectController answers with.
const moved = `<!DOCTYPE html><html><head><title>Redirecting to http://localhost/posts/stats</title></head></html>`

// php is the PHP app: its redirect route (any method, no query in the address), Livewire's update
// route (POST only), and a 404 for anything else. asked has each request it was forwarded. The app asks its
// health when it starts, for the name of its session cookie: that isn't one of them.
func php(t *testing.T, asked *[]string) string {
	t.Helper()
	key, err := bridge.DeriveKey(appKey)
	if err != nil {
		t.Fatal(err)
	}
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.RequestURI == "/_cognate-bridge/health" {
			body := `{"ok":true,"result":{"protocol":"` + bridge.Protocol + `","max_execution_time":30,"session_cookie":"php_session"}}`
			w.Header().Set("Content-Type", "application/json")
			w.Header().Set(bridge.HeaderSignature, key.Sign(bridge.ResponsePayload(r.Header.Get(bridge.HeaderNonce), http.StatusOK, []byte(body))))
			_, _ = io.WriteString(w, body)

			return
		}
		target, forwarded := strings.CutPrefix(r.RequestURI, "/_cognate-bridge/forward")
		if !forwarded {
			t.Errorf("PHP was asked %s", r.RequestURI)
			http.NotFound(w, r)

			return
		}
		nonce := r.Header.Get(bridge.HeaderNonce)
		if !key.Verify(bridge.ForwardPayload(r.Method, target, r.Header.Get(bridge.HeaderTimestamp), nonce, r.Header.Get(bridge.HeaderForward)), r.Header.Get(bridge.HeaderSignature)) {
			t.Errorf("%s %s isn't signed", r.Method, target)
		}
		*asked = append(*asked, r.Method+" "+target)
		status, body := http.StatusNotFound, "PHP's 404"
		switch path, _, _ := strings.Cut(target, "?"); {
		case path == "/old-posts":
			w.Header().Set("Location", "http://localhost/posts/stats")
			status, body = http.StatusMovedPermanently, moved
		case path == bridge.Livewire(appKey)+"/update" && r.Method == http.MethodPost:
			status, body = http.StatusOK, "updated"
		case path == bridge.Livewire(appKey)+"/update":
			w.Header().Set("Allow", "POST")
			status, body = http.StatusMethodNotAllowed, "PHP's 405"
		case path == "/extra/page":
			status, body = http.StatusOK, "extra"
		}
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.Header().Set(bridge.HeaderSignature, key.Sign(bridge.ForwardResponsePayload(nonce, status)))
		w.WriteHeader(status)
		_, _ = io.WriteString(w, body)
	}))
	t.Cleanup(server.Close)

	return server.URL
}

// start builds the app as main does, with COGNATE_BRIDGE_FORWARD as given.
func start(t *testing.T, url, forward string) *laravel.App {
	t.Helper()
	for name, value := range map[string]string{
		"APP_KEY":                appKey,
		"APP_DEBUG":              "false",
		"APP_BASE_PATH":          t.TempDir(),
		"QUEUE_CONNECTION":       "sync",
		"CACHE_STORE":            "memory",
		"SESSION_DRIVER":         "memory",
		"SESSION_COOKIE":         "own_session",
		"COGNATE_BRIDGE_URL":     url,
		"COGNATE_BRIDGE_FORWARD": forward,
	} {
		t.Setenv(name, value)
	}
	app, err := laravel.New(bootstrap.Options())
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = app.Close() })

	return app
}

// sent is a request as a browser sends it: the path in the request line, the host in its header.
func sent(method, target string) *http.Request {
	r := httptest.NewRequest(method, target, nil)
	r.Host = "localhost"

	return r
}

// TestForwardedRoutesReachPHPWithoutTheSetting: the routes the generator left to PHP are forwarded by
// the generated code itself. COGNATE_BRIDGE_FORWARD only adds to them.
func TestForwardedRoutesReachPHPWithoutTheSetting(t *testing.T) {
	update := bridge.Livewire(appKey) + "/update"
	for _, setting := range []string{"", "/extra"} {
		var asked []string
		app := start(t, php(t, &asked), setting)
		for _, c := range []struct {
			method, target string
			status         int
			header, value  string
			body           string
		}{
			// A redirect route, on its exact path, with the method and the query the browser sent.
			{"GET", "/old-posts", 301, "Location", "http://localhost/posts/stats", moved},
			{"GET", "/old-posts?page=2&q=a%20b", 301, "Location", "http://localhost/posts/stats", moved},
			{"POST", "/old-posts", 301, "Location", "http://localhost/posts/stats", moved},
			// A package's prefix. PHP decides which methods its routes take.
			{"POST", update, 200, "", "", "updated"},
			{"GET", update, 405, "Allow", "POST", "PHP's 405"},
			{"GET", bridge.Livewire(appKey) + "/none", 404, "", "", "PHP's 404"},
		} {
			asked = nil
			rec := httptest.NewRecorder()
			app.ServeHTTP(rec, sent(c.method, c.target))
			if rec.Code != c.status || rec.Body.String() != c.body || rec.Header().Get(c.header) != c.value {
				t.Errorf("setting %q, %s %s: %d %q %q", setting, c.method, c.target, rec.Code, rec.Header().Get(c.header), rec.Body)
			}
			if !slices.Equal(asked, []string{c.method + " " + c.target}) {
				t.Errorf("setting %q, %s %s: PHP was asked %q", setting, c.method, c.target, asked)
			}
		}
		// The paths next to them are this app's.
		for _, path := range []string{"/old-posts/1", "/old-postsx", "/old", bridge.Livewire(appKey) + "x", "/livewire-00000000/update"} {
			asked = nil
			rec := httptest.NewRecorder()
			app.ServeHTTP(rec, sent("GET", path))
			if rec.Code != http.StatusNotFound || len(asked) != 0 {
				t.Errorf("setting %q, GET %s: %d, and PHP was asked %q", setting, path, rec.Code, asked)
			}
		}
		asked = nil
		rec := httptest.NewRecorder()
		app.ServeHTTP(rec, sent("GET", "/extra/page"))
		if want := map[string]int{"": 404, "/extra": 200}[setting]; rec.Code != want || (len(asked) == 1) != (want == 200) {
			t.Errorf("setting %q, GET /extra/page: %d, and PHP was asked %q", setting, rec.Code, asked)
		}
	}
}

// TestAWholeAddressDoesntReachPHP: net/http drops the Host header of such a request, so the app can't
// tell whether it names the same host.
func TestAWholeAddressDoesntReachPHP(t *testing.T) {
	var asked []string
	app := start(t, php(t, &asked), "")
	rec := httptest.NewRecorder()
	app.ServeHTTP(rec, httptest.NewRequest("GET", "http://localhost/old-posts", nil))
	if rec.Code != http.StatusBadRequest || rec.Body.Len() != 0 || len(asked) != 0 {
		t.Errorf("%d %q, and PHP was asked %q", rec.Code, rec.Body, asked)
	}
}

// TestAForwardedRouteWithoutPHPIsA502: a PHP app that can't be reached isn't a missing page.
func TestAForwardedRouteWithoutPHPIsA502(t *testing.T) {
	app := start(t, "http://127.0.0.1:9", "")
	for _, path := range []string{"/old-posts", bridge.Livewire(appKey) + "/update"} {
		rec := httptest.NewRecorder()
		app.ServeHTTP(rec, sent("GET", path))
		if rec.Code != http.StatusBadGateway {
			t.Errorf("GET %s: %d, want 502\n%s", path, rec.Code, rec.Body)
		}
	}
}

// TestTheAppNeedsTheBridgesAddress: without COGNATE_BRIDGE_URL the app doesn't start, and names it.
func TestTheAppNeedsTheBridgesAddress(t *testing.T) {
	t.Setenv("APP_KEY", appKey)
	t.Setenv("APP_BASE_PATH", t.TempDir())
	t.Setenv("COGNATE_BRIDGE_URL", "")
	said := ""
	func() {
		defer func() {
			if caught := recover(); caught != nil {
				said, _ = caught.(string)
			}
		}()
		app, err := laravel.New(bootstrap.Options())
		if err != nil {
			said = err.Error()

			return
		}
		_ = app.Close()
	}()
	if !strings.Contains(said, "COGNATE_BRIDGE_URL is not set") {
		t.Errorf("the app said %q", said)
	}
}
