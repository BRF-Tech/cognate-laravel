package bridgetests

import (
	"net/http"
	"net/http/httptest"
	"net/http/httputil"
	"net/url"
	"strings"
	"sync/atomic"
	"testing"

	"app/bootstrap"

	laravel "go.laravel.com"
)

// start is the app beside the PHP at address, with settings of its own.
func start(t *testing.T, address string, settings map[string]string) (*laravel.App, error) {
	t.Helper()
	for name, value := range map[string]string{
		"APP_KEY": appKey, "APP_DEBUG": "false", "APP_BASE_PATH": t.TempDir(), "APP_NAME": "Harbour",
		"QUEUE_CONNECTION": "sync", "CACHE_STORE": "memory", "SESSION_DRIVER": "memory",
		"SESSION_COOKIE": "", "COGNATE_SESSION_COOKIE": "", "COGNATE_BRIDGE_URL": address,
	} {
		t.Setenv(name, value)
	}
	for name, value := range settings {
		t.Setenv(name, value)
	}
	app, err := laravel.New(bootstrap.Options())
	if err == nil {
		t.Cleanup(func() { _ = app.Close() })
	}

	return app, err
}

func page(app *laravel.App) *http.Response {
	req := httptest.NewRequest(http.MethodGet, ownPage, nil)
	req.Header.Set("Accept", "text/html")
	rec := httptest.NewRecorder()
	app.ServeHTTP(rec, req)

	return rec.Result()
}

// TestTheAppsCookieIsntPHPsNow: the name php-facts read isn't the one PHP has now.
func TestTheAppsCookieIsntPHPsNow(t *testing.T) {
	var asked []string
	app, err := start(t, php(t, &asked), map[string]string{"SESSION_COOKIE": "php_session"})
	if err != nil {
		t.Fatal(err)
	}
	if name := app.Config().Session.Cookie; name != "app_go_session" {
		t.Errorf("the app's session cookie is %q", name)
	}
	if res := page(app); res.StatusCode != http.StatusOK {
		t.Errorf("a page: %d", res.StatusCode)
	}

	if _, err := start(t, php(t, &asked), map[string]string{"COGNATE_SESSION_COOKIE": "php_session"}); err == nil || !strings.Contains(err.Error(), "COGNATE_SESSION_COOKIE") {
		t.Errorf("an app told to take PHP's name: %v", err)
	}
}

// TestPHPsCookieIsKnownLate: PHP answers after the app has started, with the name the app has taken. Never a page
// with two cookies of one name, whose form would answer 419.
func TestPHPsCookieIsKnownLate(t *testing.T) {
	var asked []string
	address, err := url.Parse(php(t, &asked))
	if err != nil {
		t.Fatal(err)
	}
	var up atomic.Bool
	proxy := &httputil.ReverseProxy{Rewrite: func(r *httputil.ProxyRequest) { r.SetURL(address) }}
	late := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !up.Load() {
			w.WriteHeader(http.StatusServiceUnavailable)

			return
		}
		proxy.ServeHTTP(w, r)
	}))
	t.Cleanup(late.Close)
	app, err := start(t, late.URL, map[string]string{"SESSION_COOKIE": "php_session"})
	if err != nil {
		t.Fatal(err)
	}
	up.Store(true)
	if res := page(app); res.StatusCode != http.StatusInternalServerError || len(res.Cookies()) != 0 {
		t.Errorf("a page: %d with %v", res.StatusCode, res.Cookies())
	}
}
