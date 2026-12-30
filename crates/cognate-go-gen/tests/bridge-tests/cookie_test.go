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
	apphp "app/php"

	laravel "go.laravel.com"
	"go.laravel.com/config"
	"go.laravel.com/crypt"
	"go.laravel.com/web"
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
	opt := bootstrap.Options()
	stacks := opt.Middleware
	opt.Middleware = func(m *laravel.Middleware, cfg *config.Config) {
		stacks(m, cfg)
		m.Web.Append(web.MiddlewareFunc(func(r *web.Request, next web.Next) *web.Response {
			if r.Header.Get("User-Agent") == renamed {
				name := "new_session"
				apphp.PHPsCookie.Store(&name)
			}

			return next(r)
		}))
	}
	app, err := laravel.New(opt)
	if err == nil {
		t.Cleanup(func() { _ = app.Close() })
	}

	return app, err
}

// renamed is the browser during whose request another one finds a new name for PHP's cookie.
const renamed = "renamed"

func page(app *laravel.App) *http.Response { return pageFor(app, "") }

func pageFor(app *laravel.App, agent string) *http.Response {
	req := httptest.NewRequest(http.MethodGet, ownPage, nil)
	req.Header.Set("Accept", "text/html")
	req.Header.Set("User-Agent", agent)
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

// TestPHPsCookieIsKnownLate: PHP answers after the app has started, with the name the app has taken. The browser
// gets no session cookie before that, and PHP's alone after it, so its form isn't a 419. An app started then takes
// another name, and the browser goes from one to the other with PHP's session.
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
	settings := map[string]string{"SESSION_COOKIE": "php_session"}
	first, err := start(t, late.URL, settings)
	if err != nil {
		t.Fatal(err)
	}
	if name := first.Config().Session.Cookie; name != "php_session" {
		t.Errorf("without PHP the app's session cookie is %q", name)
	}
	if res := page(first); res.StatusCode < 500 || len(res.Cookies()) != 0 {
		t.Errorf("a page without PHP: %d with %v", res.StatusCode, res.Cookies())
	}
	up.Store(true)
	second, err := start(t, late.URL, settings)
	if err != nil {
		t.Fatal(err)
	}
	// Whatever the second one keeps for itself is under a name of its own.
	own := second.Config().Session.Cookie
	if own == "php_session" {
		t.Errorf("with PHP the app's session cookie is %q", own)
	}
	for name, app := range map[string]*laravel.App{"the one started before PHP": first, "one started after it": second} {
		res := page(app)
		var sessions []*http.Cookie
		for _, c := range res.Cookies() {
			if c.Name != "XSRF-TOKEN" && (app == first || c.Name != own) {
				sessions = append(sessions, c)
			}
		}
		if res.StatusCode != http.StatusOK || len(sessions) != 1 || sessions[0].Name != "php_session" {
			t.Errorf("%s: a page: %d with %v", name, res.StatusCode, res.Cookies())

			continue
		}
		req := httptest.NewRequest(http.MethodPost, "http://localhost/notes", strings.NewReader("title=short"))
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		req.Header.Set("X-CSRF-TOKEN", token)
		req.AddCookie(sessions[0])
		rec := httptest.NewRecorder()
		app.ServeHTTP(rec, req)
		if rec.Code != http.StatusOK {
			t.Errorf("%s: its form: %d", name, rec.Code)
		}
	}
	var sessions []*http.Cookie
	for _, c := range pageFor(first, renamed).Cookies() {
		if c.Name == "php_session" {
			sessions = append(sessions, c)
		}
	}
	if len(sessions) != 1 {
		t.Errorf("PHP's name changes during a page: %d cookies have the old one", len(sessions))
	}
	encrypter, err := crypt.New(appKey, crypt.AES256CBC)
	if err != nil {
		t.Fatal(err)
	}
	for _, c := range sessions {
		payload, err := url.PathUnescape(c.Value)
		if err != nil {
			t.Fatal(err)
		}
		if id, err := encrypter.DecryptString(payload); err != nil || !strings.HasSuffix(id, strings.Repeat("i", 40)) {
			t.Errorf("PHP's name changes during a page: a cookie that isn't PHP's (%v)", err)
		}
	}
	page(first)
	// PHP goes away again.
	up.Store(false)
	if res := page(first); res.StatusCode < 500 || len(res.Cookies()) != 0 {
		t.Errorf("a page after PHP: %d with %v", res.StatusCode, res.Cookies())
	}
}
