package bridge

import (
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"go.laravel.com"
	"go.laravel.com/auth"
	"go.laravel.com/config"
	"go.laravel.com/cookie"
	"go.laravel.com/crypt"
	"go.laravel.com/routing"
	"go.laravel.com/web"
)

// goApp is a Laravel Go app with Laravel's default middleware stacks, the forwarded prefixes
// on its bare routes, and routes that read the PHP user, in and out of the web group.
func goApp(t *testing.T, client *Client) *httptest.Server {
	t.Helper()
	me := func(r *web.Request) *web.Response {
		user, ran := UserOf(r)

		return web.JSON(map[string]any{"user": auth.User[PhpUser](r), "id": auth.ID(r), "check": auth.Check(r), "ran": ran, "same": user == nil || user.ID == auth.ID(r)})
	}
	app, err := laravel.New(laravel.Options{
		Env: config.NewEnv(map[string]string{
			"APP_KEY":        testAppKey,
			"APP_ENV":        "local",
			"SESSION_COOKIE": "go_session",
		}),
		Logger: slog.New(slog.DiscardHandler),
		Routes: laravel.Routes{
			Web: func(route *routing.Router, _ *config.Config) {
				users := route.Middleware(UserMiddleware{Client: client})
				users.Get("/me", me)
				route.Middleware(UserMiddleware{Client: client, Required: true}).Get("/must", me)
				route.Get("/session/visitor", func(r *web.Request) *web.Response {
					if _, err := client.SessionTouchFrom(r, r.Cookies(), nil, false, VisitorOf(r)); err != nil {
						return web.Fail(err)
					}
					if _, err := client.SessionWriteFrom(r, r.Cookies(), VisitorOf(r), Migrate(true)); err != nil {
						return web.Fail(err)
					}

					return web.JSON(true)
				})
				route.Get("/session/migrate", func(r *web.Request) *web.Response {
					written, err := client.SessionWrite(r, r.Cookies(), Migrate(true))
					if err != nil {
						return web.Fail(err)
					}
					res := web.JSON(map[string]bool{"written": true})
					if written.Cookie != nil {
						c, err := written.Cookie.Cookie()
						if err != nil {
							return web.Fail(err)
						}
						res.WithCookie(c)
					}

					return res
				})
			},
			Bare: func(route *routing.Router, _ *config.Config) {
				client.ForwardRoutes(route)
				route.Middleware(UserMiddleware{Client: client}).Get("/bare/me", me)
			},
		},
	})
	if err != nil {
		t.Fatalf("laravel.New: %v", err)
	}
	server := httptest.NewServer(app)
	t.Cleanup(server.Close)
	t.Cleanup(func() { app.Close() })

	return server
}

func send(t *testing.T, method, url string, body io.Reader, header map[string]string) (*http.Response, []byte) {
	t.Helper()
	request, err := http.NewRequest(method, url, body)
	if err != nil {
		t.Fatal(err)
	}
	for name, value := range header {
		request.Header.Set(name, value)
	}
	transport := &http.Transport{DisableCompression: true}
	defer transport.CloseIdleConnections()
	response, err := (&http.Client{Transport: transport, CheckRedirect: noRedirects}).Do(request)
	if err != nil {
		t.Fatal(err)
	}
	defer response.Body.Close()
	read, err := io.ReadAll(response.Body)
	if err != nil {
		t.Fatal(err)
	}

	return response, read
}

func TestSessionVisitorUsesTheRequestPeerForAnUntrustedProxy(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.SessionCookie = "php_session" })
	app := goApp(t, client)
	res, _ := send(t, "GET", app.URL+"/session/visitor", nil, map[string]string{
		"X-Forwarded-For": "198.51.100.7",
		"User-Agent":      "Example browser",
	})
	if res.StatusCode != http.StatusOK || len(s.seen()) != 2 {
		t.Fatal("expected a session touch and a session write")
	}
	for _, call := range s.seen() {
		var body struct{ Client SessionVisitor }
		if err := json.Unmarshal(call.Body, &body); err != nil {
			t.Fatal(err)
		}
		if body.Client.IP != "127.0.0.1" || body.Client.UserAgent != "Example browser" {
			t.Error("the bridge did not sign the visitor seen by the request")
		}
	}
}

func TestForwardedRoutesReachPhpWithTheBrowsersBytes(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) {
		cfg.Forward = []string{"/admin"}
		cfg.ForwardGuard.Raw = []string{"POST /admin/upload"}
	})
	s.forward = func(w http.ResponseWriter, _ *http.Request, nonce string) {
		w.Header().Add("Set-Cookie", "XSRF-TOKEN=a%3D%3D; path=/; samesite=lax")
		w.Header().Add("Set-Cookie", "php_session=b%3D%3D; path=/; httponly; samesite=lax")
		w.Header().Add("Set-Cookie", "example_seen=yes; path=/")
		w.Header()["Content-Type"] = nil
		s.signForward(w, nonce, http.StatusCreated)
		w.Write([]byte("created"))
	}
	app := goApp(t, client)

	// 3 MiB of JSON: over Laravel Go's default body limit (2 MiB), which the forwarded routes
	// don't apply, and over the check's limit for forms and JSON (2 MiB), which a route that reads
	// the raw body doesn't have; a cookie Laravel Go couldn't decrypt; a trailing slash and encoded bytes.
	payload := []byte(`{"padding":"` + strings.Repeat("x", 3<<20) + `"}`)
	cookies := "php_session=not-ours%3D%3D; XSRF-TOKEN=abc"
	response, body := send(t, "POST", app.URL+"/admin/upload/?x=1%202", bytes.NewReader(payload), map[string]string{
		"Content-Type":    "application/json",
		"Cookie":          cookies,
		"X-Forwarded-For": "198.51.100.1",
	})

	if response.StatusCode != http.StatusCreated || string(body) != "created" {
		t.Fatalf("%d %s", response.StatusCode, body)
	}
	if got := response.Header.Values("Set-Cookie"); len(got) != 3 || got[0] != "XSRF-TOKEN=a%3D%3D; path=/; samesite=lax" || got[2] != "example_seen=yes; path=/" {
		t.Errorf("Set-Cookie %q", got)
	}
	if _, typed := response.Header["Content-Type"]; typed {
		t.Errorf("a Content-Type PHP didn't send: %q", response.Header.Get("Content-Type"))
	}
	if response.Header.Get(HeaderSignature) != "" || response.Header.Get("X-Cognate-Replay-Debug") != "" {
		t.Error("the bridge's headers reached the browser")
	}
	// Laravel Go's global SecurityHeaders adds what PHP didn't send (middleware/security.go).
	t.Logf("headers Laravel Go added: X-Frame-Options=%q X-Content-Type-Options=%q X-Request-Id set=%v",
		response.Header.Get("X-Frame-Options"), response.Header.Get("X-Content-Type-Options"), response.Header.Get("X-Request-Id") != "")

	// Another route has the check's limit.
	if other, _ := send(t, "POST", app.URL+"/admin/other", bytes.NewReader(payload), map[string]string{"Content-Type": "application/json"}); other.StatusCode != http.StatusRequestEntityTooLarge {
		t.Errorf("3 MiB of JSON for a route without a raw body: %d", other.StatusCode)
	}

	sent := s.seen()[0]
	if sent.Method != "POST" || sent.Target != "/admin/upload/?x=1%202" {
		t.Errorf("%s %s", sent.Method, sent.Target)
	}
	if sha256.Sum256(sent.Body) != sha256.Sum256(payload) {
		t.Errorf("the body changed: %d bytes", len(sent.Body))
	}
	if sent.Header.Get("Cookie") != cookies || sent.Header.Get("X-Forwarded-For") != "" {
		t.Errorf("Cookie %q, X-Forwarded-For %q", sent.Header.Get("Cookie"), sent.Header.Get("X-Forwarded-For"))
	}
	host := strings.TrimPrefix(app.URL, "http://")
	want := `{"context":{},"for":"127.0.0.1","host":"` + host + `","length":` + itoa(len(payload)) + `,"proto":"http"}`
	if got := envelopeOf(t, sent); got != want {
		t.Errorf("envelope %s", got)
	}
}

func itoa(n int) string {
	encoded, _ := json.Marshal(n)

	return string(encoded)
}

func TestLaravelGoRewritesASpoofedMethodBeforeTheForward(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/admin"} })
	app := goApp(t, client)

	response, body := send(t, "POST", app.URL+"/admin/form", strings.NewReader("_method=PUT&a=1"), map[string]string{
		"Content-Type": "application/x-www-form-urlencoded",
	})
	if response.StatusCode != 200 {
		t.Fatalf("%d %s", response.StatusCode, body)
	}

	// SpoofMethods (global) made it a PUT before routing (middleware/spoofing.go); the body is
	// the browser's, and PHP's ForwardedRequests verifies the signature with getMethod(), which
	// applies the same override.
	sent := s.seen()[0]
	if sent.Method != "PUT" || string(sent.Body) != "_method=PUT&a=1" {
		t.Errorf("%s %q", sent.Method, sent.Body)
	}
}

func TestLaravelGoForwardRefusalsAndFailures(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) {
		cfg.Forward = []string{"/admin"}
		cfg.ForwardMaxBody = 1024
		cfg.ForwardMaxConcurrency = 1
		cfg.QueueTimeout = time.Second
	})
	app := goApp(t, client)

	dots, _ := send(t, "GET", app.URL+"/admin/%2e%2e/_cognate-bridge/health", nil, nil)
	outside, _ := send(t, "GET", app.URL+"/administrator", nil, nil)
	large, _ := send(t, "POST", app.URL+"/admin/upload", bytes.NewReader(make([]byte, 2048)), map[string]string{"Content-Type": "application/octet-stream"})
	t.Logf("dot segments %d, outside %d, over the limit %d", dots.StatusCode, outside.StatusCode, large.StatusCode)
	if dots.StatusCode != 400 && dots.StatusCode != 404 || outside.StatusCode != 404 || large.StatusCode != 413 {
		t.Errorf("dots %d, outside %d, large %d", dots.StatusCode, outside.StatusCode, large.StatusCode)
	}
	if len(s.seen()) != 0 {
		t.Errorf("PHP saw %d requests", len(s.seen()))
	}

	s.unsigned.Store(true)
	unsigned, body := send(t, "GET", app.URL+"/admin", nil, map[string]string{"Accept": "application/json"})
	if unsigned.StatusCode != http.StatusBadGateway || strings.Contains(string(body), "forwarded") {
		t.Errorf("unsigned: %d %s", unsigned.StatusCode, body)
	}
	s.unsigned.Store(false)

	s.forward = func(w http.ResponseWriter, r *http.Request, nonce string) {
		w.Header().Set("Content-Length", "12")
		w.Header().Set("Content-Type", "text/html")
		s.signForward(w, nonce, http.StatusOK)
		if r.Method != http.MethodHead {
			w.Write([]byte("hello, head!"))
		}
	}
	head, body := send(t, "HEAD", app.URL+"/admin/page", nil, nil)
	if head.StatusCode != 200 || head.Header.Get("Content-Length") != "12" || len(body) != 0 {
		t.Errorf("HEAD: %d %q %q", head.StatusCode, head.Header.Get("Content-Length"), body)
	}
	if last := s.seen()[len(s.seen())-1]; last.Method != http.MethodHead {
		t.Errorf("PHP saw %s", last.Method)
	}

	// A HEAD response has no stream callback. The next request needs its slot.
	next, body := send(t, "GET", app.URL+"/admin/page", nil, nil)
	if next.StatusCode != http.StatusOK || string(body) != "hello, head!" {
		t.Error("the next forward could not stream after HEAD")
	}
}

func TestPhpUserRequestIdentity(t *testing.T) {
	for _, c := range []struct{ raw, id string }{{"7", "7"}, {`"007"`, "007"}} {
		raw := `{"type":"user","id":` + c.raw + `,"attributes":{},"via":"remember"}`
		var user PhpUser
		if err := json.Unmarshal([]byte(raw), &user); err != nil {
			t.Fatal(err)
		}
		ctx := auth.WithUser(t.Context(), &user)
		got := auth.User[PhpUser](ctx)
		if got == nil || !auth.Check(ctx) || auth.ID(ctx) != c.id || got.AuthIdentifier() != c.id {
			t.Fatal("the request guard lost PHP's user identifier")
		}
		if got.AuthPassword() != "" || got.AuthRememberToken() != "" || auth.ViaRemember(ctx) {
			t.Error("the PHP identity must not supply credentials to the Go guard")
		}
		if encoded, err := json.Marshal(got); err != nil || string(encoded) != raw {
			t.Error("the PHP identity changed on its way back to the bridge")
		}
	}

	guest := auth.WithUser(t.Context(), (*PhpUser)(nil))
	if auth.Check(guest) || auth.ID(guest) != "" || auth.User[PhpUser](guest) != nil {
		t.Error("a guest must stay unauthenticated")
	}
}

func TestUserMiddlewareMakesThePhpUserTheRequestsUser(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, nil)
	app := goApp(t, client)
	encrypter, err := crypt.New(testAppKey, crypt.AES256CBC)
	if err != nil {
		t.Fatal(err)
	}
	// PHP's session cookie as PHP would set it: encrypted with the shared APP_KEY.
	encrypted := cookie.Encrypt(encrypter, "php_session", "good")
	header := map[string]string{"Cookie": "php_session=" + cookie.Escape(encrypted), "Accept": "application/json"}

	// In the web group, Laravel Go's EncryptCookies decrypts it: PHP gets the plain value.
	_, body := send(t, "GET", app.URL+"/me", nil, header)
	me := decodeMe(t, body)
	if !me.Check || me.ID != "7" || !me.Ran || !me.Same || me.User == nil || me.User.ID != "7" || me.User.Type != "user" || me.User.Via != "session" {
		t.Errorf("/me %s", body)
	}
	if name, _ := me.User.Attribute[string]("name"); name != "Ada" {
		t.Errorf("/me name %q", name)
	}
	var sentCookies struct {
		Cookies map[string]string `json:"cookies"`
	}
	json.Unmarshal(s.seen()[len(s.seen())-1].Body, &sentCookies)
	if sentCookies.Cookies["php_session"] != "good" {
		t.Errorf("PHP got %q in the web group", sentCookies.Cookies["php_session"])
	}

	// Outside it, the cookie reaches PHP as the browser sent it (encrypted; PHP decrypts it).
	send(t, "GET", app.URL+"/bare/me", nil, header)
	json.Unmarshal(s.seen()[len(s.seen())-1].Body, &sentCookies)
	if sentCookies.Cookies["php_session"] != encrypted {
		t.Errorf("PHP got %q outside the web group", sentCookies.Cookies["php_session"])
	}

	// A guest, and a route that needs a user.
	_, body = send(t, "GET", app.URL+"/me", nil, map[string]string{"Accept": "application/json"})
	if guest := decodeMe(t, body); guest.Check || guest.ID != "" || !guest.Ran || guest.User != nil {
		t.Errorf("guest %s", body)
	}
	must, _ := send(t, "GET", app.URL+"/must", nil, map[string]string{"Accept": "application/json"})
	if must.StatusCode != http.StatusUnauthorized {
		t.Errorf("/must for a guest: %d", must.StatusCode)
	}

	// A bridge failure is a 502, never a guest.
	s.unsigned.Store(true)
	failed, body := send(t, "GET", app.URL+"/me", nil, header)
	if failed.StatusCode != http.StatusBadGateway {
		t.Errorf("failure: %d %s", failed.StatusCode, body)
	}
}

type meAnswer struct {
	Check bool     `json:"check"`
	ID    string   `json:"id"`
	Ran   bool     `json:"ran"`
	Same  bool     `json:"same"`
	User  *PhpUser `json:"user"`
}

func decodeMe(t *testing.T, body []byte) meAnswer {
	t.Helper()
	var me meAnswer
	if err := json.Unmarshal(body, &me); err != nil {
		t.Fatalf("%s: %v", body, err)
	}

	return me
}

func TestPhpsSessionCookieLeavesTheWebGroupEncrypted(t *testing.T) {
	s := newStandin(t, false)
	id := strings.Repeat("Q", 40)
	s.sessionWrite = func(w http.ResponseWriter, nonce string, _ []byte) {
		s.answer(w, nonce, http.StatusOK, `{"ok":true,"result":{"cookie":{"name":"php_session","header":"php_session=`+id+`; expires=Sat, 05 Dec 2026 12:00:00 GMT; Max-Age=7200; path=/; httponly; samesite=lax"}}}`)
	}
	client := s.client(t, nil)
	app := goApp(t, client)
	encrypter, _ := crypt.New(testAppKey, crypt.AES256CBC)

	response, body := send(t, "GET", app.URL+"/session/migrate", nil, nil)
	if response.StatusCode != 200 {
		t.Fatalf("%d %s", response.StatusCode, body)
	}
	var php *http.Cookie
	for _, c := range response.Cookies() {
		if c.Name == "php_session" {
			php = c
		}
	}
	if php == nil {
		t.Fatalf("no PHP session cookie in %q", response.Header.Values("Set-Cookie"))
	}
	plain, ok := cookie.Decrypt(encrypter, "php_session", cookie.Unescape(php.Value))
	if !ok || plain != id || php.Path != "/" || !php.HttpOnly || php.MaxAge != 7200 {
		t.Errorf("PHP's session cookie %+v decrypts to %q, %v", php, plain, ok)
	}
}
