package bridgetests

import (
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"testing/fstest"

	"app/bootstrap"
	apphp "app/php"

	"github.com/brf-tech/cognate-laravel/go/bridge"
	laravel "go.laravel.com"
	"go.laravel.com/config"
	"go.laravel.com/web"
)

const (
	appKey   = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="
	nonce    = "00112233445566778899aabbccddeeff"
	ownPage  = "http://localhost/notes/new"
	listPage = "http://localhost/notes/list"
	phpsPage = "http://localhost/panel/notes"
)

var token = strings.Repeat("t", 40)

// php is the PHP app's health and session/touch.
func php(t *testing.T) string {
	t.Helper()
	key, err := bridge.DeriveKey(appKey)
	if err != nil {
		t.Fatal(err)
	}
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var body string
		switch r.URL.Path {
		case "/_cognate-bridge/health":
			body = `{"ok":true,"result":{"protocol":"` + bridge.Protocol + `","max_execution_time":30,"session_cookie":"php_session"}}`
		case "/_cognate-bridge/session/touch":
			body = `{"ok":true,"result":{"id":"` + strings.Repeat("i", 40) + `","token":"` + token + `","started":false,"config":{"cookie":"php_session","lifetime":120,"expire_on_close":false,"path":"/","domain":null,"secure":null,"http_only":true,"same_site":"lax","partitioned":false},"xsrf":true}}`
		default:
			http.NotFound(w, r)

			return
		}
		w.Header().Set("Content-Type", "application/json")
		w.Header().Set(bridge.HeaderSignature, key.Sign(bridge.ResponsePayload(r.Header.Get(bridge.HeaderNonce), http.StatusOK, []byte(body))))
		_, _ = io.WriteString(w, body)
	}))
	t.Cleanup(server.Close)

	return server.URL
}

// TestARefusedFormKeepsItsMessagesOrGoesToPHP checks a form PHP would refuse, in an app whose web
// routes keep PHP's session through the bridge: the messages reach the page the browser goes back
// to, or the answer says they can't.
func TestARefusedFormKeepsItsMessagesOrGoesToPHP(t *testing.T) {
	for name, value := range map[string]string{
		"APP_KEY":            appKey,
		"APP_DEBUG":          "false",
		"APP_BASE_PATH":      t.TempDir(),
		"QUEUE_CONNECTION":   "sync",
		"CACHE_STORE":        "memory",
		"SESSION_DRIVER":     "memory",
		"SESSION_COOKIE":     "own_session",
		"COGNATE_BRIDGE_URL": php(t),
	} {
		t.Setenv(name, value)
	}
	// The messages in this app's own session, as the last response left them.
	var kept string
	opt := bootstrap.Options()
	// What csrf_token() and @csrf print in a view of the request.
	printed := ""
	stacks := opt.Middleware
	opt.Middleware = func(m *laravel.Middleware, cfg *config.Config) {
		stacks(m, cfg)
		m.Web.Append(web.MiddlewareFunc(func(r *web.Request, next web.Next) *web.Response {
			var err error
			if printed, err = apphp.RenderView(r, "token", apphp.Object{}); err != nil {
				t.Error(err)
			}
			res := next(r)
			kept = ""
			if bags := r.Session().ErrorBags(); len(bags) > 0 {
				text, err := json.Marshal(bags)
				if err != nil {
					t.Error(err)
				}
				kept = string(text)
			}

			return res
		}))
	}
	views := apphp.Views
	t.Cleanup(func() { apphp.Views = views })
	apphp.Views = fstest.MapFS{"views/token.tmpl": {Data: []byte("{{csrf_token}} {{csrf_field}}")}}
	app, err := laravel.New(opt)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = app.Close() })
	send := func(req *http.Request, cookies []*http.Cookie) *http.Response {
		if req.Header.Get("Accept") == "" {
			req.Header.Set("Accept", "text/html")
		}
		for _, cookie := range cookies {
			req.AddCookie(cookie)
		}
		rec := httptest.NewRecorder()
		app.ServeHTTP(rec, req)

		return rec.Result()
	}
	page := func(cookies []*http.Cookie) *http.Response {
		return send(httptest.NewRequest(http.MethodGet, ownPage, nil), cookies)
	}
	post := func(path, body string) *http.Request {
		req := httptest.NewRequest(http.MethodPost, "http://localhost"+path, strings.NewReader(body))
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		req.Header.Set("X-CSRF-TOKEN", token)

		return req
	}
	first := page(nil)
	if first.StatusCode != http.StatusOK {
		t.Fatalf("the form's page: %d", first.StatusCode)
	}
	// Every form a page has is checked against PHP's session, by this app and by PHP.
	if want := token + ` <input type="hidden" name="_token" value="` + token + `" autocomplete="off">`; printed != want {
		t.Errorf("the views print %q, want %q", printed, want)
	}
	cookies := first.Cookies()
	// Another tab: another page of this app after the form's.
	if list := send(httptest.NewRequest(http.MethodGet, listPage, nil), cookies); list.StatusCode != http.StatusOK {
		t.Fatalf("the list: %d", list.StatusCode)
	}
	directive, signature, err := bridge.FlashRerouteDirective(appKey, bridge.AudienceGo, nonce)
	if err != nil {
		t.Fatal(err)
	}

	const (
		bare = iota
		// By the connector, which holds the body or doesn't.
		held
		streamed
	)
	for _, c := range []struct {
		path, body, referer string
		sent, want          int
	}{
		{"/notes", "title=short", phpsPage, bare, 200},
		{"/notes", "title=too+long", ownPage, bare, 302},
		{"/notes", "title=too+long", ownPage, held, 302},
		{"/notes", "title=too+long", listPage, bare, 302},
		{"/notes", "title=too+long", phpsPage, bare, 501},
		{"/notes", "title=too+long", phpsPage, held, 409},
		{"/notes", "title=too+long", phpsPage, streamed, 501},
		{"/notes", "title=too+long", "", bare, 501},
		{"/notes", "title=too+long", "", held, 409},
		{"/notes/stages", "title=", phpsPage, held, 409},
		// The first validation passed: what ran after it may have written something.
		{"/notes/stages", "title=x", phpsPage, held, 501},
		{"/notes/stages", "title=x", ownPage, held, 302},
	} {
		req := post(c.path, c.body)
		if c.referer != "" {
			req.Header.Set("Referer", c.referer)
		}
		if c.sent != bare {
			req.Header.Set("X-Cognate-Nonce", nonce)
		}
		if c.sent == held {
			req.Header.Set("X-Cognate-Replayable", "1")
		}
		res := send(req, cookies)
		if res.StatusCode != c.want {
			t.Errorf("%+v: %d", c, res.StatusCode)

			continue
		}
		wantDirective, wantSignature := "", ""
		if c.want == http.StatusConflict {
			wantDirective, wantSignature = directive, signature
		}
		if res.Header.Get(bridge.HeaderCognateDirective) != wantDirective || res.Header.Get(bridge.HeaderCognateDirectiveSignature) != wantSignature {
			t.Errorf("%+v: directive %q", c, res.Header.Get(bridge.HeaderCognateDirective))
		}
		if c.want != http.StatusFound {
			if kept != "" {
				t.Errorf("%+v kept %s", c, kept)
			}

			continue
		}
		message := "The title field must not be greater than 5 characters."
		if c.path == "/notes/stages" {
			message = "The body field is required."
		}
		if res.Header.Get("Location") != c.referer || !strings.Contains(kept, message) {
			t.Errorf("%+v: to %q with %s", c, res.Header.Get("Location"), kept)
		}
		// The form's page has them, and the page after it doesn't.
		if page(cookies); !strings.Contains(kept, message) {
			t.Errorf("%+v: the form's page has %q", c, kept)
		}
		if page(cookies); kept != "" {
			t.Errorf("%+v: the page after it has %s", c, kept)
		}
	}

	req := post("/notes", "title=")
	req.Header.Set("Accept", "application/json")
	res := send(req, cookies)
	body, _ := io.ReadAll(res.Body)
	if res.StatusCode != http.StatusUnprocessableEntity || !strings.Contains(string(body), "The title field is required.") {
		t.Errorf("a JSON request: %d %s", res.StatusCode, body)
	}
}
