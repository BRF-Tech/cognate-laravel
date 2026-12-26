package bridgetests

import (
	"cmp"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"reflect"
	"slices"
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
	// The page PHP's session saw last.
	before = "http://localhost/panel/before"
	// The browser whose touch PHP answers with a pending flash nobody asked it to look for.
	pending = "pending"
)

var token = strings.Repeat("t", 40)

// php is the PHP app's health, session/touch and session/write; asked has what each request asked of
// its session: "held" or "touched", then the ops of a close.
func php(t *testing.T, asked *[]string) string {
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
		case "/_cognate-bridge/session/write":
			var write struct {
				Ops   json.RawMessage `json:"ops"`
				Close bool            `json:"close"`
				Seen  []string        `json:"flash_seen"`
			}
			if err := json.NewDecoder(r.Body).Decode(&write); err != nil || !write.Close {
				t.Errorf("a session write that isn't the last one: %v", err)
			}
			if !slices.Equal(write.Seen, []string{"status"}) {
				t.Errorf("a close that saw %q", write.Seen)
			}
			*asked = append(*asked, string(write.Ops))
			body = `{"ok":true,"result":{"cookie":null,"id":"` + strings.Repeat("i", 40) + `","token":"` + token + `"}}`
		case "/_cognate-bridge/session/touch":
			var touch struct {
				Hold     bool `json:"hold"`
				Previous bool `json:"read_previous"`
				Client   struct {
					UserAgent string `json:"user_agent"`
				} `json:"client"`
			}
			if err := json.NewDecoder(r.Body).Decode(&touch); err != nil {
				t.Error(err)
			}
			*asked = append(*asked, map[bool]string{true: "held", false: "touched"}[touch.Hold])
			body = `{"ok":true,"result":{"id":"` + strings.Repeat("i", 40) + `","token":"` + token + `","started":false,"config":{"cookie":"php_session","lifetime":120,"expire_on_close":false,"path":"/","domain":null,"secure":null,"http_only":true,"same_site":"lax","partitioned":false},"xsrf":true,"flash_seen":["status"]` + map[bool]string{true: `,"previous_url":"` + before + `"`}[touch.Previous] + `}}`
			if touch.Client.UserAgent == pending {
				body = `{"ok":true,"result":{"id":null,"token":null,"started":false,"config":null,"xsrf":false,"flash_consumed":false,"flash_pending":true}}`
			}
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

// TestARefusedFormLeavesItsMessagesInPHPsSession checks a form PHP would refuse, in an app whose web
// routes keep PHP's session through the bridge: the messages and the input go to PHP's session with
// the request's one save, or the answer says they can't.
func TestARefusedFormLeavesItsMessagesInPHPsSession(t *testing.T) {
	var asked []string
	for name, value := range map[string]string{
		"APP_KEY":            appKey,
		"APP_DEBUG":          "false",
		"APP_BASE_PATH":      t.TempDir(),
		"QUEUE_CONNECTION":   "sync",
		"CACHE_STORE":        "memory",
		"SESSION_DRIVER":     "memory",
		"SESSION_COOKIE":     "own_session",
		"COGNATE_BRIDGE_URL": php(t, &asked),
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
	post := func(path, body string) *http.Request {
		req := httptest.NewRequest(http.MethodPost, "http://localhost"+path, strings.NewReader(body))
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		req.Header.Set("X-CSRF-TOKEN", token)

		return req
	}
	first := send(httptest.NewRequest(http.MethodGet, ownPage, nil), nil)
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
	// A page that reads is touched and saved at once.
	if !slices.Equal(asked, []string{"touched", "touched"}) {
		t.Errorf("the pages asked %q", asked)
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
		{"/notes", "title=too+long", phpsPage, bare, 302},
		{"/notes", "title=too+long", phpsPage, held, 302},
		// Another site, too.
		{"/notes", "title=too+long", "https://outside.example.test/form?via=other", bare, 302},
		// PHP's session names the page before it.
		{"/notes", "title=too+long", "", bare, 302},
		{"/notes", "title=too+long", "", streamed, 302},
		{"/notes", "title=too+long", "", held, 302},
		{"/notes/stages", "title=x", "", held, 302},
		{"/notes/stages", "title=x", phpsPage, held, 302},
		{"/notes/stages", "title=x", ownPage, held, 302},
		// Into the error bag the form names.
		{"/notes?_error_bag=note", "title=too+long", ownPage, bare, 302},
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
		asked = nil
		res := send(req, cookies)
		if res.StatusCode != c.want {
			t.Errorf("%+v: %d", c, res.StatusCode)

			continue
		}
		// This app answers it, behind the connector too.
		if directive := res.Header.Get(bridge.HeaderCognateDirective); directive != "" {
			t.Errorf("%+v: directive %q", c, directive)
		}
		if c.want != http.StatusFound {
			// Saved once.
			if !slices.Equal(asked, []string{"held", "[]"}) {
				t.Errorf("%+v asked %q", c, asked)
			}

			continue
		}
		field, message := "title", "The title field must not be greater than 5 characters."
		if c.path == "/notes/stages" {
			field, message = "body", "The body field is required."
		}
		title := strings.ReplaceAll(strings.TrimPrefix(c.body, "title="), "+", " ")
		bag, more := "default", ""
		if strings.Contains(c.path, "_error_bag") {
			bag, more = "note", `,"_error_bag":"note"`
		}
		want := []string{"held", `[{"op":"input","refused":["current_password","password","password_confirmation"],"values":{"title":"` + title + `"` + more + `}},{"op":"errors","values":{"` + field + `":["` + message + `"]},"bag":"` + bag + `"}]`}
		if res.Header.Get("Location") != cmp.Or(c.referer, before) || !sameJSON(asked, want) {
			t.Errorf("%+v: to %q with %q, want %q", c, res.Header.Get("Location"), asked, want)
		}
		// None of it is kept here.
		if send(httptest.NewRequest(http.MethodGet, ownPage, nil), cookies); kept != "" {
			t.Errorf("%+v: this app's session has %s", c, kept)
		}
	}

	req := post("/notes", "title=")
	req.Header.Set("Accept", "application/json")
	res := send(req, cookies)
	body, _ := io.ReadAll(res.Body)
	if res.StatusCode != http.StatusUnprocessableEntity || !strings.Contains(string(body), "The title field is required.") {
		t.Errorf("a JSON request: %d %s", res.StatusCode, body)
	}

	// The page doesn't run without its flash.
	req = httptest.NewRequest(http.MethodGet, listPage, nil)
	req.Header.Set("User-Agent", pending)
	printed = ""
	if res := send(req, nil); res.StatusCode != http.StatusInternalServerError || printed != "" {
		t.Errorf("a pending flash: %d, and the page printed %q", res.StatusCode, printed)
	}
}

// sameJSON compares a request's two notes: how it was touched, and the ops of its close.
func sameJSON(got, want []string) bool {
	if len(got) != 2 || got[0] != want[0] {
		return false
	}
	var a, b any
	if json.Unmarshal([]byte(got[1]), &a) != nil || json.Unmarshal([]byte(want[1]), &b) != nil {
		return false
	}

	return reflect.DeepEqual(a, b)
}
