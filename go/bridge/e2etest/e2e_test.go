// Package e2etest runs the bridge's Go client end to end against Cognate's example PHP app
// (examples/medialibrary/php, under php artisan serve), through a Laravel Go app that uses the
// client: its PHP user, its calls, its forwarded routes and its session writes. Without
// COGNATE_GO_E2E_PHP_URL the tests skip.
//
// The environment the run script exports: COGNATE_GO_E2E_PHP_URL (http://127.0.0.1:8000), APP_KEY
// (the example's public test key), MEDIA_EXAMPLE_INBOX (the PHP app's shared inbox),
// optionally COGNATE_GO_E2E_EXTERNAL_URL (the PHP app on a non-loopback address) and
// COGNATE_GO_E2E_TIMINGS (requests per timing, 0 to skip).
package e2etest

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"html"
	"io"
	"log/slog"
	"maps"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"net/http/httptrace"
	"net/url"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/brf-tech/cognate-laravel/go/bridge"
	"go.laravel.com"
	"go.laravel.com/auth"
	"go.laravel.com/config"
	"go.laravel.com/cookie"
	"go.laravel.com/crypt"
	"go.laravel.com/routing"
	"go.laravel.com/web"
)

// The example's seeded users (database/seeders/DatabaseSeeder.php): test credentials only.
const (
	ada      = "ada@example.com"
	bob      = "bob@example.com"
	password = "example-password"
)

type env struct {
	phpURL  string
	appKey  string
	client  *bridge.Client
	app     *httptest.Server
	browser *http.Client
}

func setup(t *testing.T) *env {
	t.Helper()
	phpURL := os.Getenv("COGNATE_GO_E2E_PHP_URL")
	if phpURL == "" {
		t.Skip("COGNATE_GO_E2E_PHP_URL isn't set: the run script starts the example PHP app")
	}
	appKey := os.Getenv("APP_KEY")
	if appKey == "" {
		t.Fatal("APP_KEY isn't set")
	}

	vars := map[string]string{
		"APP_KEY":                         appKey,
		"APP_ENV":                         "local",
		"SESSION_COOKIE":                  "example_go_session",
		"COGNATE_BRIDGE_URL":              phpURL,
		"COGNATE_BRIDGE_TIMEOUT":          "25",
		"COGNATE_BRIDGE_FORWARD":          "/panel," + bridge.LivewirePrefix,
		"COGNATE_BRIDGE_FORWARD_RAW":      "POST /panel/whoami",
		"COGNATE_BRIDGE_FORWARD_UPLOADS":  "POST /panel/upload",
		"COGNATE_BRIDGE_FORWARD_MAX_BODY": strconv.Itoa(8 << 20),
	}
	cfg := bridge.ConfigFrom(config.NewEnv(vars))
	client, err := bridge.New(cfg, appKey)
	if err != nil {
		t.Fatal(err)
	}

	me := func(r *web.Request) *web.Response {
		return web.JSON(map[string]any{"user": auth.User[bridge.PhpUser](r), "id": auth.ID(r)})
	}
	tenant := web.MiddlewareFunc(func(r *web.Request, next web.Next) *web.Response {
		host := r.Hostname()
		if !strings.HasSuffix(host, ".localhost") {
			return next(r)
		}
		found, err := client.ResolveContext(r, "tenant", "domain", host)
		if err != nil {
			return web.Fail(&web.Error{Status: http.StatusBadGateway, Err: err})
		}
		if found == nil {
			return web.Abort(http.StatusNotFound)
		}

		return next(r.WithContext(bridge.InContext(r.Context(), found)))
	})
	app, err := laravel.New(laravel.Options{
		Env:    config.NewEnv(vars),
		Logger: slog.New(slog.DiscardHandler),
		Routes: laravel.Routes{
			Web: func(route *routing.Router, _ *config.Config) {
				route.Middleware(bridge.UserMiddleware{Client: client}).Get("/me", me)
				route.Get("/session/migrate", func(r *web.Request) *web.Response {
					written, err := client.SessionWrite(r, r.Cookies(), bridge.Migrate(true))
					if err != nil {
						return web.Fail(err)
					}
					res := web.JSON(map[string]bool{"cookie": written.Cookie != nil})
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
				client.ForwardRoutes(route, tenant)
				route.Middleware(bridge.UserMiddleware{Client: client}).Get("/bare/me", me)
			},
		},
	})
	if err != nil {
		t.Fatalf("laravel.New: %v", err)
	}
	server := httptest.NewServer(app)
	t.Cleanup(server.Close)
	t.Cleanup(func() { app.Close() })
	t.Cleanup(client.CloseIdleConnections)

	return &env{
		phpURL:  phpURL,
		appKey:  appKey,
		client:  client,
		app:     server,
		browser: &http.Client{Transport: &http.Transport{DisableCompression: true}, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }},
	}
}

// A page is a response as a browser sees it.
type page struct {
	status  int
	header  http.Header
	body    []byte
	cookies map[string]string
}

func (p page) json(t *testing.T) map[string]any {
	t.Helper()
	var decoded map[string]any
	if err := json.Unmarshal(p.body, &decoded); err != nil {
		t.Fatalf("%d %s: %v", p.status, p.body, err)
	}

	return decoded
}

// do sends a request as a browser, to base + path, with cookies and headers.
func (e *env) do(t *testing.T, method, base, path string, body io.Reader, cookies map[string]string, header map[string]string) page {
	t.Helper()
	request, err := http.NewRequest(method, base+path, body)
	if err != nil {
		t.Fatal(err)
	}
	for name, value := range header {
		if name == "Host" {
			request.Host = value

			continue
		}
		request.Header.Set(name, value)
	}
	if len(cookies) > 0 {
		request.Header.Set("Cookie", cookieHeader(cookies))
	}
	response, err := e.browser.Do(request)
	if err != nil {
		t.Fatal(err)
	}
	defer response.Body.Close()
	read, err := io.ReadAll(response.Body)
	if err != nil {
		t.Fatal(err)
	}

	return page{status: response.StatusCode, header: response.Header, body: read, cookies: setCookies(response.Header)}
}

// setCookies returns name=value of each Set-Cookie, as a browser sends them back.
func setCookies(header http.Header) map[string]string {
	cookies := map[string]string{}
	for _, value := range header.Values("Set-Cookie") {
		pair, _, _ := strings.Cut(value, ";")
		if name, value, ok := strings.Cut(pair, "="); ok {
			cookies[strings.TrimSpace(name)] = strings.TrimSpace(value)
		}
	}

	return cookies
}

func cookieHeader(cookies map[string]string) string {
	var pairs []string
	for _, name := range slices.Sorted(maps.Keys(cookies)) {
		pairs = append(pairs, name+"="+cookies[name])
	}

	return strings.Join(pairs, "; ")
}

// login logs in through the PHP app's own login form and returns the browser's cookies.
func (e *env) login(t *testing.T, email string, remember bool) map[string]string {
	t.Helper()
	form := e.do(t, "GET", e.phpURL, "/login", nil, nil, nil)
	if form.status != 200 {
		t.Fatalf("GET /login: %d", form.status)
	}
	token := between(t, string(form.body), `name="_token" value="`, `"`)
	values := url.Values{"_token": {html.UnescapeString(token)}, "email": {email}, "password": {password}}
	if remember {
		values.Set("remember", "1")
	}
	cookies := form.cookies
	logged := e.do(t, "POST", e.phpURL, "/login", strings.NewReader(values.Encode()), cookies, map[string]string{
		"Content-Type": "application/x-www-form-urlencoded",
		"Accept":       "application/json",
	})
	if logged.status != 200 {
		t.Fatalf("POST /login: %d %s", logged.status, logged.body)
	}
	for name, value := range logged.cookies {
		cookies[name] = value
	}

	return cookies
}

func between(t *testing.T, text, before, after string) string {
	t.Helper()
	_, rest, found := strings.Cut(text, before)
	if !found {
		t.Fatalf("%q not found in %.400s", before, text)
	}
	value, _, _ := strings.Cut(rest, after)

	return value
}

func unique(prefix string) string {
	return fmt.Sprintf("%s-%d-%d", prefix, os.Getpid(), time.Now().UnixNano())
}

func TestHealthAndSchema(t *testing.T) {
	e := setup(t)
	ctx := context.Background()

	health, err := e.client.Check(ctx, bridge.Expect{SessionCookie: "example_go_session"})
	if err != nil {
		t.Fatal(err)
	}
	if health.Protocol != bridge.Protocol || health.SessionCookie != "example_php_session" || !strings.HasPrefix(health.SchemaDigest, "sha256:") {
		t.Errorf("%+v", health)
	}
	t.Logf("PHP side: %s %s on %s, package %s", health.PHP, health.Laravel, health.SAPI, health.Package)

	schema, err := e.client.Schema(ctx)
	if err != nil {
		t.Fatal(err)
	}
	var document struct {
		Protocol string `json:"protocol"`
		Digest   string `json:"digest"`
	}
	json.Unmarshal(schema, &document)
	if document.Protocol != bridge.Protocol || document.Digest != health.SchemaDigest {
		t.Errorf("schema %s %s", document.Protocol, document.Digest)
	}

	if _, err := e.client.Call(ctx, "diagnostics", "ping", map[string]string{"message": "digest"}, &bridge.CallOptions{Schema: health.SchemaDigest}); err != nil {
		t.Errorf("the right digest: %v", err)
	}
	if _, err := e.client.Call(ctx, "diagnostics", "ping", map[string]string{"message": "digest"}, &bridge.CallOptions{Schema: "sha256:" + strings.Repeat("0", 64)}); bridge.Code(err) != "schema_mismatch" || bridge.Status(err) != 409 {
		t.Errorf("another digest: %v", err)
	}
	if _, err := e.client.Check(ctx, bridge.Expect{SchemaDigest: "sha256:other"}); err == nil {
		t.Error("Check accepts another digest")
	}
}

func TestPhpUserIsTheUserLoggedInToPhp(t *testing.T) {
	e := setup(t)
	cookies := e.login(t, ada, false)
	accept := map[string]string{"Accept": "application/json"}

	// In the web group, Laravel Go's EncryptCookies decrypts PHP's cookie (the same APP_KEY);
	// outside it, the cookie reaches PHP encrypted, and PHP decrypts it.
	for _, path := range []string{"/me", "/bare/me"} {
		answer := e.do(t, "GET", e.app.URL, path, nil, cookies, accept).json(t)
		user, _ := answer["user"].(map[string]any)
		attributes, _ := user["attributes"].(map[string]any)
		if answer["id"] != "1" || user["type"] != "user" || user["id"] != float64(1) || attributes["name"] != "Ada Example" || attributes["email"] != ada || user["via"] != "session" {
			t.Errorf("%s: %v", path, answer)
		}
	}

	if guest := e.do(t, "GET", e.app.URL, "/me", nil, nil, accept).json(t); guest["user"] != nil || guest["id"] != "" {
		t.Errorf("guest: %v", guest)
	}
	if forged := e.do(t, "GET", e.app.URL, "/bare/me", nil, map[string]string{"example_php_session": "forged"}, accept).json(t); forged["user"] != nil {
		t.Errorf("forged: %v", forged)
	}

	// The remember-me cookie alone (the session expired) finds the user, without logging in.
	remembered := map[string]string{}
	for name, value := range e.login(t, ada, true) {
		if strings.HasPrefix(name, "remember_web_") {
			remembered[name] = value
		}
	}
	if len(remembered) != 1 {
		t.Fatalf("no remember-me cookie: %v", remembered)
	}
	user, err := e.client.AuthUser(context.Background(), bridge.ParseCookies(cookieHeader(remembered)), nil)
	if err != nil || user == nil || user.ID != "1" || user.Via != "remember" {
		t.Errorf("remember-me: %+v %v", user, err)
	}
}

func TestCallsReachTheExposedMethods(t *testing.T) {
	e := setup(t)
	ctx := context.Background()
	inbox := os.Getenv("MEDIA_EXAMPLE_INBOX")
	if inbox == "" {
		t.Fatal("MEDIA_EXAMPLE_INBOX isn't set")
	}

	t.Run("media.add", func(t *testing.T) {
		name := unique("notes") + ".txt"
		if err := os.WriteFile(filepath.Join(inbox, name), []byte("Hello from Laravel Go"), 0o644); err != nil {
			t.Fatal(err)
		}
		media, err := e.client.CallAs[map[string]any](ctx, "media", "add", map[string]any{"post": bridge.Model("post", 1), "path": name, "collection": "attachments"}, nil)
		if err != nil {
			t.Fatal(err)
		}
		owner, _ := media["owner"].(map[string]any)
		if media["fileName"] != name || media["mimeType"] != "text/plain" || media["size"] != float64(21) || media["collection"] != "attachments" || owner["type"] != "post" || owner["id"] != float64(1) {
			t.Errorf("%v", media)
		}
		if _, err := os.Stat(filepath.Join(inbox, name)); !errors.Is(err, os.ErrNotExist) {
			t.Error("medialibrary didn't move the file out of the inbox")
		}
		listed, err := e.client.CallAs[[]map[string]any](ctx, "media", "list", map[string]any{"post": bridge.Model("post", 1), "collection": "attachments"}, &bridge.CallOptions{Idempotent: true})
		if err != nil || !slices.ContainsFunc(listed, func(m map[string]any) bool { return m["fileName"] == name }) {
			t.Errorf("media.list: %v", err)
		}
		// The example's InboxException is a PublicException: its message crosses the bridge.
		_, err = e.client.Call(ctx, "media", "add", map[string]any{"post": bridge.Model("post", 1), "path": "../.env"}, nil)
		if php, ok := errors.AsType[*bridge.PhpError](err); !ok || php.Code != "application_error" || !strings.Contains(php.Message, "inside the shared inbox") {
			t.Errorf("a path out of the inbox: %v", err)
		}
	})

	t.Run("diagnostics", func(t *testing.T) {
		if pong, err := e.client.CallAs[string](ctx, "diagnostics", "ping", map[string]string{"message": "Ünïcode / \"quotes\" <b>"}, nil); err != nil || pong != "Ünïcode / \"quotes\" <b>" {
			t.Errorf("ping %q %v", pong, err)
		}
		sample := json.RawMessage(`{"sample":{"title":"Ünïcode / \"quotes\"","visibility":"unlisted","priority":3,"numbers":[1,2,3],"labels":{"tr":"Merhaba"},"history":[1,2],"ratio":0.5,"pinned":true,"publishedAt":"2026-12-02T10:00:00.000+00:00","note":null}}`)
		echoed, err := e.client.Call(ctx, "diagnostics", "echo", sample, nil)
		var sent, got any
		json.Unmarshal(sample, &sent)
		json.Unmarshal(echoed, &got)
		if err != nil || !reflect.DeepEqual(sent.(map[string]any)["sample"], got) {
			t.Errorf("echo %s %v", echoed, err)
		}

		_, err = e.client.Call(ctx, "diagnostics", "fail", nil, nil)
		php, ok := errors.AsType[*bridge.PhpError](err)
		if !ok || php.Status != 500 || php.Code != "application_error" || php.Exception != "RuntimeException" || php.TraceID == "" {
			t.Errorf("fail: %v", err)
		}
		if text := fmt.Sprint(err); strings.Contains(text, ".env") || strings.Contains(text, "Could not open") {
			t.Errorf("PHP's message reached Go: %s", text)
		}
		if _, err := e.client.Call(ctx, "media", "purge", map[string]any{"post": bridge.Model("post", 1)}, nil); bridge.Code(err) != "not_exposed" || bridge.Status(err) != 404 {
			t.Errorf("purge: %v", err)
		}
		if _, err := e.client.Call(ctx, "diagnostics", "refuse", map[string]int{"status": 409}, nil); bridge.Code(err) != "http_error" || bridge.Status(err) != 409 {
			t.Errorf("refuse: %v", err)
		}
		if _, err := e.client.Call(ctx, "diagnostics", "ping", map[string]int{"message": 1}, nil); bridge.Code(err) != "invalid_arguments" {
			t.Errorf("a number for a string: %v", err)
		}
	})

	t.Run("idempotency keys", func(t *testing.T) {
		counter, key := unique("counter"), unique("key")
		options := &bridge.CallOptions{IdempotencyKey: key}
		first, replayed1, err1 := e.client.Replayed(ctx, "diagnostics", "increment", map[string]string{"name": counter}, options)
		again, replayed2, err2 := e.client.Replayed(ctx, "diagnostics", "increment", map[string]string{"name": counter}, options)
		fresh, err3 := e.client.CallAs[int](ctx, "diagnostics", "increment", map[string]string{"name": counter}, nil)
		if err := errors.Join(err1, err2, err3); err != nil {
			t.Fatal(err)
		}
		if string(first) != string(again) || replayed1 || !replayed2 || strconv.Itoa(fresh) == string(first) {
			t.Errorf("first %s (%v), again %s (%v), fresh %d", first, replayed1, again, replayed2, fresh)
		}
	})

	t.Run("acting_as", func(t *testing.T) {
		adaUser, err := e.client.AuthUser(ctx, bridge.ParseCookies(cookieHeader(e.login(t, ada, false))), nil)
		if err != nil || adaUser == nil {
			t.Fatalf("%v %v", adaUser, err)
		}
		bobUser, err := e.client.AuthUser(ctx, bridge.ParseCookies(cookieHeader(e.login(t, bob, false))), nil)
		if err != nil || bobUser == nil {
			t.Fatalf("%v %v", bobUser, err)
		}
		title := unique("Renamed")
		args := map[string]any{"post": bridge.Model("post", 1), "title": title}

		renamed, err := e.client.CallAs[string](ctx, "account", "renamePost", args, &bridge.CallOptions{ActingAs: bridge.As(adaUser)})
		if err != nil || renamed != title {
			t.Errorf("as Ada: %q %v", renamed, err)
		}
		if _, err := e.client.Call(ctx, "account", "renamePost", args, &bridge.CallOptions{ActingAs: bridge.As(bobUser)}); bridge.Code(err) != "forbidden" || bridge.Status(err) != 403 {
			t.Errorf("as Bob: %v", err)
		}
		if _, err := e.client.Call(ctx, "account", "renamePost", args, nil); bridge.Code(err) != "unauthenticated" || bridge.Status(err) != 401 {
			t.Errorf("as a guest: %v", err)
		}
		if _, err := e.client.Call(ctx, "account", "renamePost", args, &bridge.CallOptions{ActingAs: bridge.AsID("", 999999)}); bridge.Code(err) != "acting_as_not_found" {
			t.Errorf("a user who doesn't exist: %v", err)
		}
		if id, err := e.client.CallAs[*int](ctx, "account", "whoami", nil, &bridge.CallOptions{ActingAs: bridge.As(adaUser)}); err != nil || id == nil || *id != 1 {
			t.Errorf("whoami as Ada: %v %v", id, err)
		}
		if id, err := e.client.CallAs[*int](ctx, "account", "whoami", nil, nil); err != nil || id != nil {
			t.Errorf("whoami as a guest: %v %v", id, err)
		}
	})

	t.Run("adapter", func(t *testing.T) {
		name := unique("photo") + ".txt"
		if err := os.WriteFile(filepath.Join(inbox, name), []byte("not really a photo"), 0o644); err != nil {
			t.Fatal(err)
		}
		added, err := e.client.CallAs[map[string]any](ctx, "medialibrary", "addMedia", map[string]any{"post": bridge.Model("post", 1), "file": name, "collection": "photos"}, nil)
		if err != nil || added["file_name"] != name || added["collection_name"] != "photos" || added["size"] != float64(18) {
			t.Errorf("addMedia %v %v", added, err)
		}
		count, err := e.client.CallAs[int](ctx, "medialibrary", "mediaCount", map[string]any{"post": bridge.Model("post", 1), "collection": "photos"}, &bridge.CallOptions{Idempotent: true})
		if err != nil || count < 1 {
			t.Errorf("mediaCount %d %v", count, err)
		}
		if _, err := e.client.Call(ctx, "medialibrary", "addMedia", map[string]any{"post": bridge.Model("post", 1), "file": "../" + name}, nil); bridge.Code(err) != "invalid_arguments" {
			t.Errorf("an inbox file out of the inbox: %v", err)
		}
	})

	t.Run("timeout", func(t *testing.T) {
		started := time.Now()
		_, err := e.client.Call(ctx, "diagnostics", "sleep", map[string]int{"milliseconds": 1500}, &bridge.CallOptions{Timeout: 300 * time.Millisecond})
		if timeout, ok := errors.AsType[*bridge.TimeoutError](err); !ok || timeout.Queued {
			t.Errorf("%v", err)
		}
		if elapsed := time.Since(started); elapsed > time.Second {
			t.Errorf("took %s", elapsed)
		}
	})
}

func TestTenantContexts(t *testing.T) {
	e := setup(t)
	ctx := context.Background()

	tenant, err := e.client.ResolveContext(ctx, "tenant", "domain", "acme.localhost")
	if err != nil || tenant == nil || tenant.Name != "tenant" || tenant.ID != "acme" {
		t.Fatalf("%+v %v", tenant, err)
	}
	if string(tenant.Data["driver"]) != `"sqlite"` || tenant.Data["password"] != nil || tenant.Data["username"] != nil {
		t.Errorf("data %v", tenant.Data)
	}
	if nobody, err := e.client.ResolveContext(ctx, "tenant", "domain", "nowhere.localhost"); err != nil || nobody != nil {
		t.Errorf("nowhere: %v %v", nobody, err)
	}

	inTenant := bridge.InContext(ctx, tenant)
	body := unique("note")
	if _, err := e.client.CallAs[int](inTenant, "notes", "add", map[string]string{"body": body}, nil); err != nil {
		t.Fatal(err)
	}
	notes, err := e.client.CallAs[[]string](inTenant, "notes", "all", nil, nil)
	if err != nil || !slices.Contains(notes, body) {
		t.Errorf("notes %v %v", notes, err)
	}
	if name, err := e.client.CallAs[string](inTenant, "notes", "tenant", nil, nil); err != nil || name != "acme" {
		t.Errorf("tenant %q %v", name, err)
	}
	if _, err := e.client.Call(ctx, "notes", "all", nil, nil); bridge.Code(err) != "application_error" {
		t.Errorf("outside the tenant: %v", err)
	}

	// A forwarded request in the tenant the Go app resolved from the host.
	port := e.app.URL[strings.LastIndexByte(e.app.URL, ':'):]
	inside := e.do(t, "GET", e.app.URL, "/panel/tenant", nil, nil, map[string]string{"Host": "acme.localhost" + port}).json(t)
	outside := e.do(t, "GET", e.app.URL, "/panel/tenant", nil, nil, nil).json(t)
	unknown := e.do(t, "GET", e.app.URL, "/panel/tenant", nil, nil, map[string]string{"Host": "nowhere.localhost" + port})
	if inside["tenant"] != "acme" || outside["tenant"] != nil || unknown.status != 404 {
		t.Errorf("inside %v, outside %v, unknown %d", inside, outside, unknown.status)
	}
}

func TestForwardedRequestsReachPhpAsTheBrowserSentThem(t *testing.T) {
	e := setup(t)

	whoami := e.do(t, "GET", e.app.URL, "/panel/whoami?q=hi", nil, nil, nil)
	answer := whoami.json(t)
	if whoami.status != 200 || answer["ip"] != "127.0.0.1" || answer["query"] != "hi" || answer["secure"] != false || answer["host"] != strings.TrimPrefix(e.app.URL, "http://") || fmt.Sprint(answer["cognate_headers"]) != "[]" {
		t.Errorf("whoami %d %v", whoami.status, answer)
	}
	if whoami.header.Get(bridge.HeaderSignature) != "" {
		t.Error("the signature reached the browser")
	}
	t.Logf("headers the Go app added to a forwarded answer: X-Frame-Options=%q X-Content-Type-Options=%q X-Request-Id=%v",
		whoami.header.Get("X-Frame-Options"), whoami.header.Get("X-Content-Type-Options"), whoami.header.Get("X-Request-Id") != "")

	if outside := e.do(t, "GET", e.app.URL, "/panelists", nil, nil, nil); outside.status != 404 {
		t.Errorf("/panelists %d", outside.status)
	}

	// Every Set-Cookie of PHP's answer reaches the browser as PHP wrote it: PHP's EncryptCookies
	// encrypted example_seen with APP_KEY, and Laravel Go's cookie.Decrypt reads it.
	redirect := e.do(t, "GET", e.app.URL, "/panel/go", nil, nil, nil)
	if redirect.status != 302 || !strings.HasSuffix(redirect.header.Get("Location"), "/panel/counter") || len(redirect.header.Values("Set-Cookie")) != 3 {
		t.Errorf("redirect %d %q %q", redirect.status, redirect.header.Get("Location"), redirect.header.Values("Set-Cookie"))
	}
	for _, name := range []string{"example_seen", "XSRF-TOKEN", "example_php_session"} {
		if redirect.cookies[name] == "" {
			t.Errorf("no %s cookie", name)
		}
	}
	encrypter, err := crypt.New(e.appKey, crypt.AES256CBC)
	if err != nil {
		t.Fatal(err)
	}
	if seen, ok := cookie.Decrypt(encrypter, "example_seen", cookie.Unescape(redirect.cookies["example_seen"])); !ok || seen != "yes" {
		t.Errorf("example_seen decrypts to %q, %v", seen, ok)
	}
	if cached := e.do(t, "GET", e.app.URL, "/panel/cached", nil, nil, map[string]string{"If-None-Match": `"v1"`}); cached.status != 304 || len(cached.body) != 0 {
		t.Errorf("304: %d %q", cached.status, cached.body)
	}
	if head := e.do(t, "HEAD", e.app.URL, "/panel/counter", nil, nil, nil); head.status != 200 || len(head.body) != 0 {
		t.Errorf("HEAD %d", head.status)
	}
	if private := e.do(t, "GET", e.app.URL, "/panel/private", nil, nil, nil); private.status != 302 || !strings.HasSuffix(private.header.Get("Location"), "/login") {
		t.Errorf("private %d %q", private.status, private.header.Get("Location"))
	}

	started := time.Now()
	download := e.do(t, "GET", e.app.URL, "/panel/download", nil, nil, nil)
	if download.status != 200 || len(download.body) != 32<<20 || !bytes.HasPrefix(download.body, []byte("cognate-forward-cognate-forward-")) {
		t.Errorf("download %d, %d bytes", download.status, len(download.body))
	}
	t.Logf("E2E-TIMING download 32 MiB through the Go app: %s", time.Since(started).Round(time.Millisecond))

	// Over Laravel Go's own 2 MiB body limit, under the forward limit: PHP answers (405, the
	// route is GET only), not the Go app (413).
	large := e.do(t, "POST", e.app.URL, "/panel/whoami", bytes.NewReader(bytes.Repeat([]byte("x"), 3<<20)), nil, map[string]string{"Content-Type": "application/octet-stream", "Accept": "application/json"})
	if large.status != 405 {
		t.Errorf("3 MiB: %d %.200s", large.status, large.body)
	}
	// Over COGNATE_BRIDGE_FORWARD_MAX_BODY: refused by the Go app.
	if tooLarge := e.do(t, "POST", e.app.URL, "/panel/whoami", bytes.NewReader(make([]byte, 9<<20)), nil, map[string]string{"Content-Type": "application/octet-stream"}); tooLarge.status != 413 {
		t.Errorf("9 MiB: %d", tooLarge.status)
	}
	dots := e.do(t, "GET", e.app.URL, "/panel/%2e%2e/_cognate-bridge/health", nil, nil, nil)
	if dots.status != 400 && dots.status != 404 {
		t.Errorf("dot segments: %d", dots.status)
	}
	t.Logf("dot segments answered %d", dots.status)

	// A form that spoofs its method (_method=PATCH). Laravel Go's SpoofMethods makes it a PATCH
	// before routing (middleware/spoofing.go), so the Go app forwards a PATCH, signed as one, and
	// PHP's router answers 405 (the route is POST only).
	form := map[string]string{"Content-Type": "application/x-www-form-urlencoded", "Accept": "application/json"}
	spoofed := e.do(t, "POST", e.app.URL, "/panel/upload", strings.NewReader("_method=PATCH&field=x"), nil, form)
	t.Logf("a spoofed PATCH through the Go app: %d", spoofed.status)
	if spoofed.status != 405 {
		t.Errorf("a spoofed PATCH through the Go app: %d %.200s", spoofed.status, spoofed.body)
	}
	// The same form forwarded as the browser sent it: a POST, signed as a POST. PHP's
	// ForwardedRequests checks the signature against the request's real method (since Cognate's
	// forwarded-real-method; before, getMethod() applied the override and answered an unsigned 401), and its router
	// still applies the override: the signed answer is the PATCH route's 405.
	raw := httptest.NewRequest("POST", "/panel/upload", strings.NewReader("_method=PATCH&field=x"))
	raw.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	raw.Header.Set("Accept", "application/json")
	forwarded, err := e.client.Forward(context.Background(), raw, bridge.ClientInfo{IP: "127.0.0.1", Host: "127.0.0.1:8000"})
	if err != nil {
		t.Fatalf("the same form forwarded as a POST: %v", err)
	}
	body, _ := io.ReadAll(forwarded.Body)
	forwarded.Body.Close()
	t.Logf("the same form forwarded as a POST: %d", forwarded.Status)
	if forwarded.Status != 405 {
		t.Errorf("the same form forwarded as a POST: %d %.200s", forwarded.Status, body)
	}
}

func TestLivewireAndCSRFThroughTheGoApp(t *testing.T) {
	e := setup(t)
	livewire := bridge.Livewire(e.appKey)

	counter := e.do(t, "GET", e.app.URL, "/panel/counter", nil, nil, nil)
	if counter.status != 200 {
		t.Fatalf("counter %d", counter.status)
	}
	text := string(counter.body)
	token := between(t, text, `name="csrf-token" content="`, `"`)
	snapshot := html.UnescapeString(between(t, text, `wire:snapshot="`, `"`))
	scriptSrc := pathOf(between(t, text, `<script src="`, `"`))
	updateURI := pathOf(between(t, text, `data-update-uri="`, `"`))
	cookies := counter.cookies
	if cookies["example_php_session"] == "" {
		t.Fatalf("no PHP session cookie: %v", counter.header.Values("Set-Cookie"))
	}
	if !strings.HasPrefix(scriptSrc, livewire) || !strings.HasPrefix(updateURI, livewire) {
		t.Errorf("Livewire's prefix %s; script %s, update %s", livewire, scriptSrc, updateURI)
	}

	script := e.do(t, "GET", e.app.URL, scriptSrc, nil, nil, nil)
	if script.status != 200 || len(script.body) < 10_000 {
		t.Errorf("script %d, %d bytes", script.status, len(script.body))
	}
	if modified := script.header.Get("Last-Modified"); modified != "" {
		if again := e.do(t, "GET", e.app.URL, scriptSrc, nil, nil, map[string]string{"If-Modified-Since": modified}); again.status != 304 {
			t.Errorf("script 304: %d", again.status)
		}
	} else {
		t.Log("the script has no Last-Modified: its 304 isn't checked")
	}

	update := func(tokenValue string) page {
		body, _ := json.Marshal(map[string]any{
			"_token": tokenValue,
			"components": []any{map[string]any{
				"snapshot": snapshot,
				"updates":  map[string]any{},
				"calls":    []any{map[string]any{"path": "", "method": "increment", "params": []any{}}},
			}},
		})

		return e.do(t, "POST", e.app.URL, updateURI, bytes.NewReader(body), cookies, map[string]string{
			"Content-Type":   "application/json",
			"Sec-Fetch-Site": "cross-site",
			"X-Livewire":     "1",
		})
	}
	updated := update(token)
	var effects struct {
		Components []struct {
			Effects struct {
				HTML string `json:"html"`
			} `json:"effects"`
		} `json:"components"`
	}
	json.Unmarshal(updated.body, &effects)
	if updated.status != 200 || len(effects.Components) != 1 || !strings.Contains(effects.Components[0].Effects.HTML, `<span id="count">1</span>`) {
		t.Errorf("update %d %.300s", updated.status, updated.body)
	}
	if forged := update("forged"); forged.status != 419 {
		t.Errorf("forged token: %d", forged.status)
	}

	upload := func(withToken bool, chunked bool) page {
		var body bytes.Buffer
		form := multipart.NewWriter(&body)
		form.WriteField("field", "kept")
		file, _ := form.CreateFormFile("file", "photo.txt")
		file.Write([]byte("forwarded upload"))
		form.Close()
		header := map[string]string{"Content-Type": form.FormDataContentType(), "Sec-Fetch-Site": "cross-site"}
		if withToken {
			header["X-Csrf-Token"] = token
		}
		var reader io.Reader = bytes.NewReader(body.Bytes())
		if chunked {
			reader = io.MultiReader(bytes.NewReader(body.Bytes()[:100]), bytes.NewReader(body.Bytes()[100:]))
		}

		return e.do(t, "POST", e.app.URL, "/panel/upload", reader, cookies, header)
	}
	sum := sha256.Sum256([]byte("forwarded upload"))
	for _, chunked := range []bool{false, true} {
		uploaded := upload(true, chunked)
		answer := uploaded.json(t)
		if uploaded.status != 200 || answer["name"] != "photo.txt" || answer["size"] != float64(16) || answer["field"] != "kept" || answer["sha256"] != hex.EncodeToString(sum[:]) {
			t.Errorf("upload (chunked %v): %d %v", chunked, uploaded.status, answer)
		}
	}
	if refused := upload(false, false); refused.status != 419 {
		t.Errorf("upload without a token: %d", refused.status)
	}
}

// pathOf returns the path and query of a URL Livewire wrote with url().
func pathOf(raw string) string {
	raw = html.UnescapeString(raw)
	if _, rest, ok := strings.Cut(raw, "://"); ok {
		if slash := strings.IndexByte(rest, '/'); slash >= 0 {
			return rest[slash:]
		}

		return "/"
	}

	return raw
}

func TestSessionWriteReachesPhpsSession(t *testing.T) {
	e := setup(t)
	ctx := context.Background()
	accept := map[string]string{"Accept": "application/json"}
	cookies := e.login(t, ada, false)

	if whoami := e.do(t, "GET", e.phpURL, "/whoami", nil, cookies, accept); whoami.status != 200 || whoami.json(t)["user"] != float64(1) {
		t.Fatalf("whoami %d %s", whoami.status, whoami.body)
	}

	// Only the keys cognate-bridge.session.keys lists.
	if _, err := e.client.SessionWrite(ctx, bridge.ParseCookies(cookieHeader(cookies)), bridge.Put("not_listed", 1)); bridge.Code(err) != "session_key_not_allowed" || bridge.Status(err) != 403 {
		t.Errorf("an unlisted key: %v", err)
	}
	if written, err := e.client.SessionWrite(ctx, bridge.ParseCookies(cookieHeader(cookies)), bridge.Put("cognate_go_e2e_note", map[string]any{"desk": 7})); err != nil || written.Cookie != nil {
		t.Errorf("a listed key: %v %v", written, err)
	}

	// The session's new ID, through the Go app's web group: PHP's cookie leaves it encrypted,
	// and PHP finds the session under it; the old ID is gone.
	migrated := e.do(t, "GET", e.app.URL, "/session/migrate", nil, cookies, accept)
	newCookie := migrated.cookies["example_php_session"]
	if migrated.status != 200 || newCookie == "" || newCookie == cookies["example_php_session"] {
		t.Fatalf("migrate %d %s %v", migrated.status, migrated.body, migrated.header.Values("Set-Cookie"))
	}
	renewed := map[string]string{"example_php_session": newCookie}
	if whoami := e.do(t, "GET", e.phpURL, "/whoami", nil, renewed, accept); whoami.status != 200 || whoami.json(t)["user"] != float64(1) {
		t.Errorf("the new session: %d %s", whoami.status, whoami.body)
	}
	if whoami := e.do(t, "GET", e.phpURL, "/whoami", nil, map[string]string{"example_php_session": cookies["example_php_session"]}, accept); whoami.status != 200 || whoami.json(t)["user"] != nil {
		t.Errorf("the old session: %d %s", whoami.status, whoami.body)
	}

	// A value PHP's own middleware reads: AuthenticateSession logs out a session whose
	// password hash isn't the user's.
	if _, err := e.client.SessionWrite(ctx, bridge.ParseCookies(cookieHeader(renewed)), bridge.Put("password_hash_web", "stale")); err != nil {
		t.Fatal(err)
	}
	if whoami := e.do(t, "GET", e.phpURL, "/whoami", nil, renewed, accept); whoami.status != 401 {
		t.Errorf("a stale password hash: %d %s", whoami.status, whoami.body)
	}
}

func TestTheRealServerRefuses(t *testing.T) {
	e := setup(t)
	ctx := context.Background()

	unsigned := e.do(t, "GET", e.phpURL, "/_cognate-bridge/health", nil, nil, map[string]string{"Accept": "application/json"})
	if unsigned.status != 404 || !strings.Contains(string(unsigned.body), "not_found") {
		t.Errorf("unsigned: %d %s", unsigned.status, unsigned.body)
	}
	if forward := e.do(t, "GET", e.phpURL, "/_cognate-bridge/forward/panel/whoami", nil, nil, nil); forward.status != 404 {
		t.Errorf("an unsigned forward: %d", forward.status)
	}

	// A test key made for this check, not the example's.
	other, err := bridge.New(bridge.DefaultConfig(e.phpURL), "base64:QEFCQ0RFRkdISUpLTE1OT1BRUlNUVVZXWFlaW1xdXl8=")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := other.Health(ctx); bridge.Code(err) != "signature_invalid" || bridge.Status(err) != 401 {
		t.Errorf("another key: %v", err)
	}

	external := os.Getenv("COGNATE_GO_E2E_EXTERNAL_URL")
	if external == "" {
		t.Log("COGNATE_GO_E2E_EXTERNAL_URL isn't set: the non-loopback refusal isn't checked here")

		return
	}
	outsider, _ := bridge.New(bridge.DefaultConfig(external), e.appKey)
	if _, err := outsider.Health(ctx); bridge.Code(err) != "transport_not_allowed" || bridge.Status(err) != 403 {
		t.Errorf("a non-loopback peer: %v", err)
	}
}

func TestPooledConnectionsAreReused(t *testing.T) {
	e := setup(t)
	for _, pool := range []bool{true, false} {
		cfg := bridge.DefaultConfig(e.phpURL)
		cfg.Pool = pool
		client, _ := bridge.New(cfg, e.appKey)
		reused := 0
		ctx := httptrace.WithClientTrace(context.Background(), &httptrace.ClientTrace{GotConn: func(info httptrace.GotConnInfo) {
			if info.Reused {
				reused++
			}
		}})
		for range 20 {
			if _, err := client.Call(ctx, "diagnostics", "ping", map[string]string{"message": "pool"}, nil); err != nil {
				t.Fatal(err)
			}
		}
		client.CloseIdleConnections()
		t.Logf("pool %v: %d of 20 calls on a reused connection", pool, reused)
		if !pool && reused != 0 {
			t.Errorf("pool off reused %d connections", reused)
		}
	}
}

// TestTimings measures a call, a forward through the Go app, and the same GET straight to PHP,
// like Cognate's bridge_bench: sequential requests after a warm-up, p50 and p99 in ms.
func TestTimings(t *testing.T) {
	e := setup(t)
	n, _ := strconv.Atoi(os.Getenv("COGNATE_GO_E2E_TIMINGS"))
	if n <= 0 {
		t.Skip("COGNATE_GO_E2E_TIMINGS isn't set")
	}
	ctx := context.Background()
	keepAlive := &http.Client{Transport: &http.Transport{DisableCompression: true, MaxIdleConnsPerHost: 4}}
	get := func(target string) func() error {
		return func() error {
			response, err := keepAlive.Get(target)
			if err != nil {
				return err
			}
			io.Copy(io.Discard, response.Body)
			response.Body.Close()
			if response.StatusCode != 200 {
				return fmt.Errorf("%s: %d", target, response.StatusCode)
			}

			return nil
		}
	}
	for _, measured := range []struct {
		name string
		run  func() error
	}{
		{"call", func() error {
			_, err := e.client.Call(ctx, "diagnostics", "ping", map[string]string{"message": "bench"}, nil)
			return err
		}},
		{"forward", get(e.app.URL + "/panel/whoami")},
		{"direct", get(e.phpURL + "/panel/whoami")},
	} {
		for range 50 {
			if err := measured.run(); err != nil {
				t.Fatal(err)
			}
		}
		durations := make([]time.Duration, 0, n)
		for range n {
			started := time.Now()
			if err := measured.run(); err != nil {
				t.Fatal(err)
			}
			durations = append(durations, time.Since(started))
		}
		slices.Sort(durations)
		ms := func(d time.Duration) string { return strconv.FormatFloat(float64(d.Microseconds())/1000, 'f', 2, 64) }
		t.Logf("E2E-TIMING %s n=%d p50=%s p99=%s ms", measured.name, n, ms(durations[n/2]), ms(durations[n*99/100]))
	}
}
