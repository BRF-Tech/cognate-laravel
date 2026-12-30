package apptests

// How the PHP app configures its HTTP middleware: any Host in production, and config/cors.php.

import (
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	laravel "go.laravel.com"
)

func production(t *testing.T) *laravel.App {
	t.Helper()
	t.Setenv("APP_ENV", "production")
	t.Setenv("APP_URL", "https://quay.example")

	return routesApp(t)
}

// PHP has no TrustHosts unless the app asks for it: a Host that isn't APP_URL's is served.
func TestAHostThatIsNotTheAppsIsServedInProduction(t *testing.T) {
	app := production(t)
	for _, host := range []string{"quay.example", "10.4.0.12:8080", "pier.example"} {
		req := httptest.NewRequest("GET", "/elsewhere", nil)
		req.Host = host
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		if res.Code != 404 {
			t.Errorf("Host %s returned %d, want 404", host, res.Code)
		}
	}
}

// The routes under harbour/* answer the two origins of config/cors.php and no other.
func TestCORSAnswersAsTheAppsConfigSays(t *testing.T) {
	app := production(t)
	for _, c := range []struct {
		path, origin string
		allowed      bool
	}{
		{"/harbour/1", "https://quay.example", true},
		{"/harbour/1", "https://north.pier.example", true},
		{"/harbour/1", "https://pier.example", false},
		{"/harbour/1", "https://quay.example.net", false},
		{"/api/harbour", "https://quay.example", false},
	} {
		want := ""
		if c.allowed {
			want = c.origin
		}
		req := httptest.NewRequest("OPTIONS", c.path, nil)
		req.Header.Set("Origin", c.origin)
		req.Header.Set("Access-Control-Request-Method", "POST")
		req.Header.Set("Access-Control-Request-Headers", "x-berth")
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		if got := res.Header().Get("Access-Control-Allow-Origin"); got != want {
			t.Errorf("preflight %s from %s allows %q, want %q", c.path, c.origin, got, want)
		}
		if c.allowed {
			if res.Code != 204 {
				t.Errorf("preflight %s returned %d, want 204", c.path, res.Code)
			}
			// PHP answers it before its router: behind the connector too, whatever route takes OPTIONS.
			req.Header.Set("X-Cognate-Route", "OPTIONS harbour/{berth}")
			named := httptest.NewRecorder()
			app.ServeHTTP(named, req)
			if named.Code != 204 || named.Header().Get("Cache-Control") != "no-cache, private" {
				t.Errorf("preflight %s with a route's name returned %d %v, want 204", c.path, named.Code, named.Header())
			}
			for name, value := range map[string]string{
				"Access-Control-Allow-Methods":     "GET, POST",
				"Access-Control-Allow-Headers":     "x-berth",
				"Access-Control-Allow-Credentials": "true",
				"Access-Control-Max-Age":           "600",
			} {
				if got := res.Header().Get(name); got != value {
					t.Errorf("preflight %s: %s is %q, want %q", c.path, name, got, value)
				}
			}
		}
		req = httptest.NewRequest("GET", c.path, nil)
		req.Header.Set("Origin", c.origin)
		res = httptest.NewRecorder()
		app.ServeHTTP(res, req)
		if got := res.Header().Get("Access-Control-Allow-Origin"); got != want {
			t.Errorf("GET %s from %s allows %q, want %q", c.path, c.origin, got, want)
		}
	}
}

// PHP adds neither security header. The app's session isn't PHP's, and neither is its cookie's name.
func TestAPageHasPHPsHeadersAndSessionCookie(t *testing.T) {
	app := production(t)
	res := httptest.NewRecorder()
	app.ServeHTTP(res, httptest.NewRequest("GET", "/flash/input", nil))
	for _, name := range []string{"X-Frame-Options", "X-Content-Type-Options"} {
		if got := res.Header().Get(name); got != "" {
			t.Errorf("%s: %s", name, got)
		}
	}
	var names []string
	for _, c := range res.Result().Cookies() {
		names = append(names, c.Name)
	}
	if !slices.Contains(names, "app_go_session") || slices.Contains(names, "harbour-session") {
		t.Errorf("the cookies are %v", names)
	}
}

// The app's session files are its own, also in a directory it shares with PHP or the Rust app: each of them
// deletes what it takes for expired there.
func TestSessionFilesAreTheAppsOwn(t *testing.T) {
	app := routesAppWith(t, func(*laravel.Options) { t.Setenv("SESSION_DRIVER", "file") })
	app.ServeHTTP(httptest.NewRecorder(), httptest.NewRequest("GET", "/flash/input", nil))
	dir := app.Config().App.StoragePath("framework")
	if files, _ := filepath.Glob(filepath.Join(dir, "cognate_go_sessions", "*")); len(files) != 1 {
		t.Errorf("the app's directory has %v", files)
	}
	if _, err := os.Stat(filepath.Join(dir, "sessions")); err == nil {
		t.Error("the app wrote to PHP's directory")
	}
}

// `php artisan down` closes this app too, until `php artisan up`: asked by a visitor, and by the connector
// with the route it chose.
func TestArtisanDownClosesTheApp(t *testing.T) {
	t.Run("a visitor", func(t *testing.T) { closes(t, routesApp(t), "") })
	t.Run("the connector", func(t *testing.T) {
		t.Setenv("TRUSTED_PROXIES", "127.0.0.1")
		closes(t, routesApp(t), "GET|HEAD flash/input")
	})
	// The next app of the tests has no connector.
	routesApp(t)
}

func closes(t *testing.T, app *laravel.App, route string) {
	t.Helper()
	file := app.Config().App.StoragePath("framework", "down")
	if err := os.MkdirAll(filepath.Dir(file), 0o755); err != nil {
		t.Fatal(err)
	}
	accept, named := "application/json", route
	ask := func(down, path string, status int) *httptest.ResponseRecorder {
		t.Helper()
		if err := os.WriteFile(file, []byte(down), 0o600); err != nil {
			t.Fatal(err)
		}
		if down == "" {
			if err := os.Remove(file); err != nil {
				t.Fatal(err)
			}
		}
		req := httptest.NewRequest("GET", path, nil)
		req.Header.Set("Accept", accept)
		if named != "" {
			req.Header.Set("X-Cognate-Route", named)
		}
		res := httptest.NewRecorder()
		app.ServeHTTP(res, req)
		if res.Code != status {
			t.Errorf("%s answers %d with %q, want %d", path, res.Code, down, status)
		}

		return res
	}
	down := `{"except":["elsewhere","flash/*"],"redirect":null,"retry":60,"refresh":15,"secret":null,"status":503,"template":null}`
	// Open, the page redirects back.
	ask("", "/flash/input", 302)
	closed := ask(down, "/flash/input", 503)
	if closed.Header().Get("Retry-After") != "60" || closed.Header().Get("Refresh") != "15" || !strings.Contains(closed.Body.String(), "Service Unavailable") {
		t.Errorf("%v %s", closed.Header(), closed.Body)
	}
	if got := closed.Header().Get("Cache-Control"); got != "no-cache, private" {
		t.Errorf("Cache-Control is %q", got)
	}
	if route != "" {
		// One with the name of another route gets the same, and one without a name didn't come through
		// the connector.
		named = "GET|HEAD other"
		ask(down, "/flash/input", 503)
		ask("", "/flash/input", 409)
		named = ""
		ask(down, "/flash/input", 409)
		ask("{", "/flash/input", 409)
		named = route
	} else {
		// A path PHP leaves open too, which no route has. The file alone opens none.
		ask(down, "/elsewhere", 404)
	}
	page := `{"status":500,"template":"<p>Back soon</p>"}`
	// PHP has no page for a request that expects JSON.
	if json := ask(page, "/flash/input", 500); strings.Contains(json.Body.String(), "Back soon") {
		t.Errorf("%s", json.Body)
	}
	accept = "text/html"
	if html := ask(page, "/flash/input", 500); html.Body.String() != "<p>Back soon</p>" || html.Header().Get("Cache-Control") != "no-cache, private" {
		t.Errorf("%v %s", html.Header(), html.Body)
	}
	ask(down, "/flash/input", 503)
	// One that can't be read closes the app as well.
	ask("{", "/flash/input", 503)
	ask("", "/flash/input", 302)
}
