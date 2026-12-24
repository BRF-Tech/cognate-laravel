// Package apptests holds tests of the golden routes-app as a whole (see go.mod).
package apptests

import (
	"net/http/httptest"
	"strings"
	"testing"

	laravel "go.laravel.com"
	"go.laravel.com/config"
	"go.laravel.com/cookie"
	"go.laravel.com/routing"
	"go.laravel.com/web"

	"app/bootstrap"
	"app/php"
)

// routesApp is the golden routes-app as its main builds it, with APP_DEBUG off.
func routesApp(t *testing.T) *laravel.App {
	t.Helper()

	return routesAppWith(t, nil)
}

func routesAppWith(t *testing.T, configure func(*laravel.Options)) *laravel.App {
	t.Helper()
	for name, value := range map[string]string{
		"APP_KEY":          "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
		"APP_DEBUG":        "false",
		"APP_BASE_PATH":    t.TempDir(),
		"QUEUE_CONNECTION": "sync",
		"CACHE_STORE":      "memory",
		"SESSION_DRIVER":   "memory",
	} {
		t.Setenv(name, value)
	}
	opt := bootstrap.Options()
	if configure != nil {
		configure(&opt)
	}
	app, err := laravel.New(opt)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = app.Close() })

	return app
}

func TestDefaultConnectionSticky(t *testing.T) {
	for _, tc := range []struct {
		name, hosts, sticky string
		want                config.Sticky
	}{
		{"single", "", "", config.StickyAfterWrites},
		{"split", "reader", "", config.NeverSticky},
		{"split on", "reader", "true", config.StickyAfterWrites},
		{"split off", "reader", "false", config.NeverSticky},
		{"split blank", "reader", "  ", config.NeverSticky},
		{"split invalid", "reader", "invalid", config.StickyAfterWrites},
	} {
		t.Run(tc.name, func(t *testing.T) {
			vars := map[string]string{"DB_READ_HOSTS": tc.hosts}
			if tc.sticky != "" {
				vars["DB_STICKY"] = tc.sticky
			}
			env := config.NewEnv(vars)
			cfg := config.FromEnv(env)
			cfg.Database.Connections = map[string]config.Connection{
				"other": {ReadHosts: []string{"other-reader"}, Sticky: config.StickyAfterWrites},
			}
			bootstrap.Options().Configure(cfg, env)
			if (env.Err() != nil) != (tc.sticky == "invalid") {
				t.Fatalf("unexpected configuration error: %v", env.Err())
			}
			if cfg.Database.Sticky != tc.want {
				t.Errorf("default sticky = %v, want %v", cfg.Database.Sticky, tc.want)
			}
			if other, ok := cfg.Database.Connections["other"]; !ok || other.Sticky != config.StickyAfterWrites {
				t.Error("named connection changed")
			}
		})
	}
}

// Exercise the encrypted cookie middleware as well as the native session.
// A cookie encrypted for the session itself must not serve as a token.
func TestNativeCSRFWithEncryptedCookies(t *testing.T) {
	app := routesAppWith(t, func(opt *laravel.Options) {
		stacks := opt.Middleware
		opt.Middleware = func(m *laravel.Middleware, cfg *config.Config) {
			stacks(m, cfg)
			php.WrapNativeCSRF(m.Web, php.CSRFRules{})
		}
		opt.Routes.Web = func(routes *routing.Router, _ *config.Config) {
			ok := func(*web.Request) *web.Response { return web.NoContent() }
			routes.Get("/form", ok)
			routes.Post("/form", ok)
		}
	})
	first := httptest.NewRecorder()
	app.ServeHTTP(first, httptest.NewRequest("GET", "/form", nil))
	if first.Code != 204 {
		t.Fatalf("opening the form: %d", first.Code)
	}
	cookies := first.Result().Cookies()
	var xsrf, other string
	for _, c := range cookies {
		if c.Name == "XSRF-TOKEN" {
			xsrf = cookie.Unescape(c.Value)
		} else {
			other = cookie.Unescape(c.Value)
		}
	}
	if xsrf == "" || other == "" {
		t.Fatal("missing session or XSRF cookie")
	}
	for _, c := range []struct {
		token, query string
		want         int
	}{
		{other, "", 419},
		{xsrf, "?_token=invalid", 419},
		{xsrf, "", 204},
	} {
		req := httptest.NewRequest("POST", "/form"+c.query, nil)
		req.Header.Set("Accept", "application/json")
		req.Header.Set("X-XSRF-TOKEN", c.token)
		for _, sent := range cookies {
			req.AddCookie(sent)
		}
		out := httptest.NewRecorder()
		app.ServeHTTP(out, req)
		if out.Code != c.want {
			t.Errorf("encrypted header with query %q: got %d, want %d", c.query, out.Code, c.want)
		}
	}
}

// A connection the app isn't written for stops it at start; it isn't taken for SQLite.
func TestAnotherDatabaseStopsTheAppByName(t *testing.T) {
	t.Setenv("APP_KEY", "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")
	t.Setenv("APP_BASE_PATH", t.TempDir())
	t.Setenv("DATABASE_URL", "")
	for _, name := range []string{"mysql", "mariadb", "sqlsrv"} {
		t.Setenv("DB_CONNECTION", name)
		app, err := laravel.New(bootstrap.Options())
		if err == nil {
			_ = app.Close()
		}
		if err == nil || !strings.Contains(err.Error(), name) {
			t.Errorf("DB_CONNECTION=%s: %v", name, err)
		}
	}
}
