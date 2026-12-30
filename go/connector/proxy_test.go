package connector

import (
	"bufio"
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/brf-tech/cognate-laravel/go/bridge"
)

// phpStandIn is the PHP app's bridge as far as the connector sees it: it verifies forwards
// signed with the bridge key, records their envelopes and bodies, answers GET health, and
// answers as a test says.
type phpStandIn struct {
	t      *testing.T
	key    bridge.SigningKey
	server *httptest.Server
	mu     sync.Mutex
	seen   []seenForward
	answer func(w http.ResponseWriter, f seenForward)
}

type seenForward struct {
	Method   string
	Target   string
	Nonce    string
	Envelope map[string]any
	Header   http.Header
	Body     string
}

func newPHPStandIn(t *testing.T) *phpStandIn {
	t.Helper()
	key, err := bridge.DeriveKey(testAppKey)
	if err != nil {
		t.Fatal(err)
	}
	p := &phpStandIn{t: t, key: key}
	p.answer = func(w http.ResponseWriter, f seenForward) {
		p.sign(w, f.Nonce, http.StatusOK)
		http.SetCookie(w, &http.Cookie{Name: "a", Value: "1"})
		http.SetCookie(w, &http.Cookie{Name: "b", Value: "2"})
		w.Header().Set("Content-Type", "text/plain")
		w.WriteHeader(http.StatusOK)
		io.WriteString(w, "php answered "+f.Target)
	}
	p.server = httptest.NewServer(http.HandlerFunc(p.serve))
	t.Cleanup(p.server.Close)

	return p
}

func (p *phpStandIn) sign(w http.ResponseWriter, nonce string, status int) {
	w.Header().Set(bridge.HeaderSignature, p.key.Sign(bridge.ForwardResponsePayload(nonce, status)))
}

func (p *phpStandIn) serve(w http.ResponseWriter, r *http.Request) {
	if r.URL.Path == "/_cognate-bridge/health" {
		nonce := r.Header.Get(bridge.HeaderNonce)
		body := []byte(`{"ok":true,"result":{"protocol":"cognate.bridge/1"}}`)
		w.Header().Set(bridge.HeaderSignature, p.key.Sign(bridge.ResponsePayload(nonce, http.StatusOK, body)))
		w.Write(body)

		return
	}
	target, ok := strings.CutPrefix(r.RequestURI, "/_cognate-bridge/forward")
	if !ok {
		http.Error(w, "not a forward", http.StatusNotFound)

		return
	}
	envelope := r.Header.Get(bridge.HeaderForward)
	nonce := r.Header.Get(bridge.HeaderNonce)
	payload := bridge.ForwardPayload(r.Method, target, r.Header.Get(bridge.HeaderTimestamp), nonce, envelope)
	if !p.key.Verify(payload, r.Header.Get(bridge.HeaderSignature)) {
		http.Error(w, "bad signature", http.StatusUnauthorized)

		return
	}
	raw, _ := base64.RawURLEncoding.DecodeString(envelope)
	var decoded map[string]any
	json.Unmarshal(raw, &decoded)
	body, _ := io.ReadAll(r.Body)
	f := seenForward{Method: r.Method, Target: target, Nonce: nonce, Envelope: decoded, Header: r.Header.Clone(), Body: string(body)}
	p.mu.Lock()
	p.seen = append(p.seen, f)
	p.mu.Unlock()
	p.answer(w, f)
}

func (p *phpStandIn) forwards() []seenForward {
	p.mu.Lock()
	defer p.mu.Unlock()

	return append([]seenForward(nil), p.seen...)
}

// rustStandIn is a generated app as a plain upstream.
type rustStandIn struct {
	key    bridge.SigningKey
	server *httptest.Server
	hits   atomic.Int32
	mu     sync.Mutex
	last   *http.Request
	body   string
	answer func(w http.ResponseWriter, r *http.Request)
}

func newRustStandIn(t *testing.T) *rustStandIn {
	t.Helper()
	key, err := bridge.PeerKey(testAppKey, bridge.AudienceRust)
	if err != nil {
		t.Fatal(err)
	}
	u := &rustStandIn{key: key}
	u.answer = func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/plain")
		io.WriteString(w, "rust answered "+r.RequestURI)
	}
	u.server = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		u.hits.Add(1)
		body, _ := io.ReadAll(r.Body)
		u.mu.Lock()
		u.last, u.body = r.Clone(r.Context()), string(body)
		u.mu.Unlock()
		u.answer(w, r)
	}))
	t.Cleanup(u.server.Close)

	return u
}

func (u *rustStandIn) seen() (*http.Request, string) {
	u.mu.Lock()
	defer u.mu.Unlock()

	return u.last, u.body
}

// reroute answers a signed reroute to PHP, as a generated app's session middleware does when
// PHP's session has pending flash.
func (u *rustStandIn) reroute(w http.ResponseWriter, r *http.Request) {
	u.rerouteFor(w, r, "flash_pending")
}

func (u *rustStandIn) rerouteFor(w http.ResponseWriter, r *http.Request, reason string) {
	header, signature, err := SignDirective(u.key, r.Header.Get(HeaderNonce), http.StatusConflict, Directive{Kind: KindReroute, To: PHP, Reason: reason, V: 1})
	if err != nil {
		panic(err)
	}
	w.Header().Set(HeaderDirective, header)
	w.Header().Set(HeaderDirectiveSignature, signature)
	w.WriteHeader(http.StatusConflict)
}

// testRoutes: things are the generated app's, a form POST and the rest are PHP's, admin is a
// package prefix.
func testRoutes() []Route {
	return []Route{
		plainRoute("GET|HEAD things/{thing}", "rust", 0, []string{"GET", "HEAD"}, "(?s)^/things/(?:[^/]+)$"),
		plainRoute("POST things", PHP, 1, []string{"POST"}, "(?s)^/things$"),
		plainRoute("PUT|PATCH things/{thing}", "rust", 2, []string{"PUT", "PATCH"}, "(?s)^/things/(?:[^/]+)$"),
		plainRoute("GET|HEAD socket", "rust", 3, []string{"GET", "HEAD"}, "(?s)^/socket$"),
		plainRoute("GET|HEAD php-socket", PHP, 4, []string{"GET", "HEAD"}, "(?s)^/php\\-socket$"),
	}
}

type harness struct {
	t         *testing.T
	php       *phpStandIn
	rust      *rustStandIn
	connector *Connector
	server    *httptest.Server
	client    *http.Client
	logs      *bytes.Buffer
}

func newHarness(t *testing.T, configure func(*Config)) *harness {
	t.Helper()

	return newHarnessWithApps(t, configure, nil)
}

func newHarnessWithApps(t *testing.T, configure func(*Config), apps func(map[string]App)) *harness {
	t.Helper()

	return newHarnessWithTable(t, configure, apps, nil)
}

// newHarnessWithTable lets a test add to the compiled table before it is signed.
func newHarnessWithTable(t *testing.T, configure func(*Config), apps func(map[string]App), table func(map[string]any)) *harness {
	t.Helper()
	h := &harness{t: t, php: newPHPStandIn(t), rust: newRustStandIn(t), logs: &bytes.Buffer{}}
	compiled := compiledTable(t, testRoutes(), []Prefix{{Prefix: "/admin", Owner: PHP}})
	if table != nil {
		var document map[string]any
		if err := json.Unmarshal(compiled, &document); err != nil {
			t.Fatal(err)
		}
		table(document)
		var err error
		if compiled, err = json.Marshal(document); err != nil {
			t.Fatal(err)
		}
	}
	listed := testApps(h.php.server.URL, h.rust.server.URL)
	if apps != nil {
		apps(listed)
	}
	signed, err := Sign(compiled, SignOptions{Version: 9, IssuedAt: "2026-12-06T12:00:00Z", Apps: listed}, tableKey(t))
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(t.TempDir(), "routes.json")
	if err := os.WriteFile(path, signed, 0o600); err != nil {
		t.Fatal(err)
	}
	cfg := Config{
		Table: path, AppKey: testAppKey, AppEnv: "testing", Timeout: 5 * time.Second,
		HealthInterval: time.Hour, DownAfter: 1, MaxBody: 1 << 20, ReplayMaxBody: 64 << 10,
		PHPConcurrency: 8, MaxInputVars: 1000,
		Logger: slog.New(slog.NewTextHandler(h.logs, &slog.HandlerOptions{Level: slog.LevelDebug})),
	}
	if configure != nil {
		configure(&cfg)
	}
	h.connector, err = New(cfg)
	if err != nil {
		t.Fatal(err)
	}
	h.server = httptest.NewServer(h.connector)
	t.Cleanup(h.server.Close)
	h.client = &http.Client{CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}

	return h
}

func (h *harness) do(method, target string, body io.Reader, header http.Header) (*http.Response, string) {
	h.t.Helper()
	request, err := http.NewRequest(method, h.server.URL+target, body)
	if err != nil {
		h.t.Fatal(err)
	}
	for name, values := range header {
		request.Header[name] = values
	}
	response, err := h.client.Do(request)
	if err != nil {
		h.t.Fatal(err)
	}
	defer response.Body.Close()
	text, _ := io.ReadAll(response.Body)

	return response, string(text)
}

func TestRoutesGoToTheirOwners(t *testing.T) {
	h := newHarness(t, nil)

	response, text := h.do("GET", "/things/7?x=1", nil, http.Header{"Cookie": {"s=abc"}, "X-Cognate-Replay-Act-As": {"web:1"}, "X-Cognate-Nonce": {"forged"}})
	if response.StatusCode != 200 || text != "rust answered /things/7?x=1" {
		t.Fatalf("a rust route: %d %q", response.StatusCode, text)
	}
	seen, _ := h.rust.seen()
	if seen.Host != strings.TrimPrefix(h.server.URL, "http://") || seen.Header.Get("X-Forwarded-For") != "127.0.0.1" ||
		seen.Header.Get("X-Forwarded-Proto") != "http" || seen.Header.Get("Cookie") != "s=abc" ||
		seen.Header.Get("X-Cognate-Replay-Act-As") != "" || seen.Header.Get(HeaderNonce) == "forged" || seen.Header.Get(HeaderNonce) == "" {
		t.Fatalf("the upstream saw %v %v", seen.Host, seen.Header)
	}

	response, text = h.do("POST", "/things", strings.NewReader("name=x"), http.Header{"Content-Type": {"application/x-www-form-urlencoded"}})
	if response.StatusCode != 200 || text != "php answered /things" || len(response.Header.Values("Set-Cookie")) != 2 {
		t.Fatalf("a php route: %d %q %v", response.StatusCode, text, response.Header)
	}
	f := h.php.forwards()[0]
	table := f.Envelope["table"].(map[string]any)
	if f.Envelope["fallback"] != FallbackApprox || f.Body != "name=x" || table["digest"] != h.connector.Table().Digest || table["version"] != float64(9) {
		t.Fatalf("the forward: %+v", f)
	}

	h.do("GET", "/nowhere", nil, nil)
	h.do("GET", "/admin/users", nil, nil)
	h.do("DELETE", "/things/7", nil, nil)
	got := h.php.forwards()
	if got[1].Envelope["fallback"] != FallbackUnmatched || got[2].Envelope["fallback"] != FallbackPrefix || got[3].Envelope["fallback"] != FallbackUnmatched {
		t.Fatalf("fallbacks: %v %v %v", got[1].Envelope, got[2].Envelope, got[3].Envelope)
	}
	if _, ok := got[1].Envelope["route"]; ok {
		t.Fatal("a fallback named a route")
	}
}

func TestAPHPRouteIsNamedInTheEnvelope(t *testing.T) {
	h := newHarness(t, nil)
	response, _ := h.do("POST", "/things", nil, nil)
	f := h.php.forwards()[0]
	if response.StatusCode != 200 || f.Envelope["route"] != "POST things" || f.Envelope["replayable"] != true {
		t.Fatalf("%d %v", response.StatusCode, f.Envelope)
	}
}

func TestAFlashPendingRerouteReplaysTheRequestToPHP(t *testing.T) {
	h := newHarness(t, nil)
	h.rust.answer = h.rust.reroute
	response, text := h.do("PUT", "/things/7", strings.NewReader("title=x"), http.Header{"Content-Type": {"application/x-www-form-urlencoded"}, "Cookie": {"s=abc"}})
	if response.StatusCode != 200 || text != "php answered /things/7" {
		t.Fatalf("%d %q", response.StatusCode, text)
	}
	f := h.php.forwards()[0]
	if f.Envelope["fallback"] != FallbackReroute || f.Body != "title=x" || f.Header.Get("Cookie") != "s=abc" || f.Method != "PUT" {
		t.Fatalf("the replay: %+v", f)
	}
	if response.Header.Get(HeaderDirective) != "" {
		t.Fatal("the directive reached the client")
	}
}

// TestInputOnlyPHPCanJudgeGoesToPHP: a route whose owner looks at the input first, without a
// session. PHP gets the request once and whole: when the owner sends it back, and without asking the
// owner what it would send back anyway.
func TestInputOnlyPHPCanJudgeGoesToPHP(t *testing.T) {
	const form = "application/x-www-form-urlencoded"
	large := "title=" + strings.Repeat("x", 100<<10)
	for name, c := range map[string]struct {
		contentType, body string
		reason            string
		status            int
		asked, forwards   int
	}{
		"the owner answers":       {form, "title=x", "", 200, 1, 0},
		"the owner sends it back": {form, "title=x", "input", 200, 1, 1},
		"another reason":          {form, "title=x", "other", 502, 1, 0},
		"JSON that doesn't parse": {"application/json", "{", "input", 400, 1, 0},
		"a body not held":         {form, large, "input", 200, 0, 1},
		"a multipart form":        {`Multipart/form-data; boundary=B`, "--B\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nx\r\n--B--\r\n", "input", 200, 0, 1},
	} {
		t.Run(name, func(t *testing.T) {
			h := newHarnessWithTable(t, nil, nil, func(document map[string]any) {
				for _, r := range document["routes"].([]any) {
					if r := r.(map[string]any); r["id"] == "PUT|PATCH things/{thing}" {
						r["input"], r["session"] = true, false
					}
				}
			})
			if c.reason != "" {
				h.rust.answer = func(w http.ResponseWriter, r *http.Request) { h.rust.rerouteFor(w, r, c.reason) }
			}
			response, text := h.do("PUT", "/things/7", strings.NewReader(c.body), http.Header{"Content-Type": {c.contentType}})
			got := h.php.forwards()
			if response.StatusCode != c.status || int(h.rust.hits.Load()) != c.asked || len(got) != c.forwards {
				t.Fatalf("%d %q, the owner asked %d times, PHP %d", response.StatusCode, text, h.rust.hits.Load(), len(got))
			}
			if c.forwards == 1 && (got[0].Envelope["fallback"] != FallbackInput || got[0].Body != c.body || got[0].Method != "PUT") {
				t.Fatalf("the forward: %+v", got[0])
			}
			if seen, _ := h.rust.seen(); seen != nil && seen.Header.Get(HeaderReplayable) != "1" {
				t.Fatal("the owner isn't told the connector holds the request")
			}
		})
	}
}

func TestBrokenDirectivesAndRefusalsAre502(t *testing.T) {
	cases := map[string]func(h *harness){
		"a forged reroute": func(h *harness) {
			h.rust.answer = func(w http.ResponseWriter, r *http.Request) {
				w.Header().Set(HeaderDirective, "eyJraW5kIjoicmVyb3V0ZSJ9")
				w.Header().Set(HeaderDirectiveSignature, strings.Repeat("0", 64))
				w.WriteHeader(http.StatusConflict)
			}
		},
		"a reroute of a body that isn't held": func(h *harness) {
			h.rust.answer = h.rust.reroute
		},
		"a reroute from php (a loop)": func(h *harness) {
			h.rust.answer = h.rust.reroute
			h.php.answer = func(w http.ResponseWriter, f seenForward) {
				header, signature, _ := SignDirective(h.php.key, f.Nonce, http.StatusConflict, Directive{Kind: KindReroute, To: PHP, Reason: "flash_pending", V: 1})
				w.Header().Set(HeaderDirective, header)
				w.Header().Set(HeaderDirectiveSignature, signature)
				h.php.sign(w, f.Nonce, http.StatusConflict)
				w.WriteHeader(http.StatusConflict)
			}
		},
		"a route mismatch": func(h *harness) {
			h.php.answer = func(w http.ResponseWriter, f seenForward) {
				header, signature, _ := SignDirective(h.php.key, f.Nonce, http.StatusConflict, Directive{Kind: KindError, Code: "route_mismatch", Expected: "POST things", Matched: "POST other", V: 1})
				w.Header().Set(HeaderDirective, header)
				w.Header().Set(HeaderDirectiveSignature, signature)
				h.php.sign(w, f.Nonce, http.StatusConflict)
				w.WriteHeader(http.StatusConflict)
			}
		},
		"an unsigned php answer": func(h *harness) {
			h.php.answer = func(w http.ResponseWriter, _ seenForward) {
				w.WriteHeader(http.StatusOK)
			}
		},
	}
	for name, setup := range cases {
		t.Run(name, func(t *testing.T) {
			h := newHarness(t, nil)
			setup(h)
			var response *http.Response
			switch name {
			case "a reroute of a body that isn't held":
				response, _ = h.do("PUT", "/things/7", strings.NewReader(strings.Repeat("x", 100<<10)), nil)
			case "a reroute from php (a loop)":
				response, _ = h.do("PUT", "/things/7", strings.NewReader("title=x"), http.Header{"Content-Type": {"application/x-www-form-urlencoded"}})
			case "a forged reroute":
				response, _ = h.do("GET", "/things/7", nil, nil)
			default:
				response, _ = h.do("POST", "/things", nil, nil)
			}
			if response.StatusCode != http.StatusBadGateway {
				t.Fatalf("%d, want 502", response.StatusCode)
			}
		})
	}
}

// mismatch answers a signed route_mismatch, as a generated app does when its own match isn't the
// route the connector named.
func (u *rustStandIn) mismatch(w http.ResponseWriter, r *http.Request) {
	header, signature, err := SignDirective(u.key, r.Header.Get(HeaderNonce), http.StatusConflict, Directive{Kind: KindError, Code: "route_mismatch", Expected: r.Header.Get(HeaderRoute), Matched: "GET|HEAD things/other", V: 1})
	if err != nil {
		panic(err)
	}
	w.Header().Set(HeaderDirective, header)
	w.Header().Set(HeaderDirectiveSignature, signature)
	w.WriteHeader(http.StatusConflict)
}

func TestTheUpstreamIsToldTheRouteAndAClientCantForgeIt(t *testing.T) {
	h := newHarness(t, nil)
	forged := http.Header{HeaderRoute: {"GET|HEAD socket"}}
	// A route the generated app owns: the connector's own route ID, never the client's.
	response, _ := h.do("GET", "/things/7", nil, forged)
	seen, _ := h.rust.seen()
	if response.StatusCode != 200 || seen.Header.Values(HeaderRoute)[0] != "GET|HEAD things/{thing}" || len(seen.Header.Values(HeaderRoute)) != 1 {
		t.Fatalf("%d, the upstream saw %v", response.StatusCode, seen.Header.Values(HeaderRoute))
	}
	// A route PHP owns: the client's header doesn't reach PHP, which reads the route from the
	// signed envelope.
	response, _ = h.do("POST", "/things", nil, forged)
	f := h.php.forwards()[0]
	if response.StatusCode != 200 || f.Header.Get(HeaderRoute) != "" || f.Envelope["route"] != "POST things" {
		t.Fatalf("%d, PHP saw %v %v", response.StatusCode, f.Header, f.Envelope)
	}
	// A fallback to PHP: no route header either.
	h.do("GET", "/nowhere", nil, forged)
	if f := h.php.forwards()[1]; f.Header.Get(HeaderRoute) != "" {
		t.Fatalf("PHP saw %v", f.Header)
	}
}

func TestARouteMismatchIs502AndNeverReplayedToPHP(t *testing.T) {
	h := newHarness(t, nil)
	h.rust.answer = h.rust.mismatch
	// A body the connector holds: a reroute would replay it, a mismatch must not.
	response, text := h.do("PUT", "/things/7", strings.NewReader("title=x"), http.Header{"Content-Type": {"text/plain"}})
	if response.StatusCode != http.StatusBadGateway || strings.Contains(text, "php answered") {
		t.Fatalf("%d %q", response.StatusCode, text)
	}
	if n := len(h.php.forwards()); n != 0 {
		t.Fatalf("a mismatch reached PHP %d times", n)
	}
	if response.Header.Get(HeaderDirective) != "" {
		t.Fatal("the directive reached the client")
	}
	if !strings.Contains(h.logs.String(), "route_mismatch") {
		t.Fatalf("the log doesn't name the mismatch: %s", h.logs.String())
	}
	// The same 409 signed for another nonce, or by PHP's key, is a forgery: 502 too.
	h.rust.answer = func(w http.ResponseWriter, r *http.Request) {
		header, signature, _ := SignDirective(h.rust.key, "", http.StatusConflict, Directive{Kind: KindError, Code: "route_mismatch", V: 1})
		w.Header().Set(HeaderDirective, header)
		w.Header().Set(HeaderDirectiveSignature, signature)
		w.WriteHeader(http.StatusConflict)
	}
	if response, _ := h.do("GET", "/things/7", nil, nil); response.StatusCode != http.StatusBadGateway || len(h.php.forwards()) != 0 {
		t.Fatalf("an answer bound to no nonce: %d", response.StatusCode)
	}
}

func TestARerouteAndAMismatchAreToldApartByTheirKind(t *testing.T) {
	h := newHarness(t, nil)
	h.rust.answer = h.rust.reroute
	form := http.Header{"Content-Type": {"application/x-www-form-urlencoded"}}
	if response, text := h.do("PUT", "/things/7", strings.NewReader("title=x"), form); response.StatusCode != 200 || text != "php answered /things/7" {
		t.Fatalf("a reroute: %d %q", response.StatusCode, text)
	}
	h.rust.answer = h.rust.mismatch
	if response, _ := h.do("PUT", "/things/7", strings.NewReader("title=x"), form); response.StatusCode != http.StatusBadGateway {
		t.Fatalf("a mismatch: %d", response.StatusCode)
	}
	if n := len(h.php.forwards()); n != 1 {
		t.Fatalf("PHP got %d requests, want the reroute's one", n)
	}
}

func TestTheHealthProbeNamesTheTablesRouteForTheHealthPath(t *testing.T) {
	withHealth := func(path string) func(map[string]App) {
		return func(apps map[string]App) {
			app := apps["rust"]
			app.Health = path
			apps["rust"] = app
		}
	}
	h := newHarnessWithApps(t, nil, withHealth("/socket"))
	h.connector.probeAll(context.Background())
	seen, _ := h.rust.seen()
	if seen == nil || seen.Header.Get(HeaderRoute) != "GET|HEAD socket" || seen.Header.Get(HeaderNonce) == "" {
		t.Fatalf("the probe sent %v", seen)
	}
	if !h.connector.up("rust") {
		t.Fatal("the app isn't up")
	}

	// A health path no route of the table matches: no header, a warning, and a 409 from the
	// app's route check still counts as alive (logged once).
	h = newHarnessWithApps(t, nil, withHealth("/healthz"))
	if !strings.Contains(h.logs.String(), "the health path names no route of the table") {
		t.Fatalf("no warning: %s", h.logs.String())
	}
	h.rust.answer = h.rust.mismatch
	h.connector.probeAll(context.Background())
	h.connector.probeAll(context.Background())
	seen, _ = h.rust.seen()
	if seen.Header.Get(HeaderRoute) != "" || !h.connector.up("rust") {
		t.Fatalf("the probe sent %v; up %v", seen.Header, h.connector.up("rust"))
	}
	if n := strings.Count(h.logs.String(), "the health probe was answered 409"); n != 1 {
		t.Fatalf("logged %d times", n)
	}
}

func TestADownAppIs502WithoutAConnection(t *testing.T) {
	h := newHarness(t, nil)
	h.rust.server.Close()
	response, _ := h.do("GET", "/things/7", nil, nil)
	if response.StatusCode != http.StatusBadGateway {
		t.Fatalf("an upstream that doesn't answer: %d", response.StatusCode)
	}
	h.connector.probeAll(t.Context())
	if h.connector.up("rust") || !h.connector.up(PHP) {
		t.Fatal("the probes didn't mark rust down and php up")
	}
	response, _ = h.do("GET", "/things/7", nil, nil)
	if response.StatusCode != http.StatusBadGateway {
		t.Fatalf("a down app: %d", response.StatusCode)
	}
	health, text := h.do("GET", HealthPath, nil, nil)
	if health.StatusCode != http.StatusServiceUnavailable || !strings.Contains(text, `"rust":{"up":false`) {
		t.Fatalf("health: %d %s", health.StatusCode, text)
	}
	response, _ = h.do("POST", "/things", nil, nil)
	if response.StatusCode != 200 {
		t.Fatalf("php is still up: %d", response.StatusCode)
	}
}

func TestRequestsTheConnectorRefuses(t *testing.T) {
	h := newHarness(t, nil)
	for target, want := range map[string]int{
		"/things/../admin": http.StatusBadRequest,
		"/things/%2e%2e/x": http.StatusBadRequest,
		"/things/%2E/x":    http.StatusBadRequest,
		"/things/./x":      http.StatusBadRequest,
		"/things/%ff":      http.StatusBadRequest,
		"/things/%c0%af":   http.StatusBadRequest,
		"/things/\xff":     http.StatusBadRequest,
		"/things/a#b":      http.StatusBadRequest,
		// A whole address.
		"http://other.example/things/7": http.StatusBadRequest,
	} {
		conn, err := net.Dial("tcp", strings.TrimPrefix(h.server.URL, "http://"))
		if err != nil {
			t.Fatal(err)
		}
		fmt.Fprintf(conn, "GET %s HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n", target)
		response, err := http.ReadResponse(bufio.NewReader(conn), nil)
		conn.Close()
		if err != nil {
			t.Fatal(err)
		}
		if response.StatusCode != want {
			t.Errorf("%s: %d, want %d", target, response.StatusCode, want)
		}
	}
	conn, err := net.Dial("tcp", strings.TrimPrefix(h.server.URL, "http://"))
	if err != nil {
		t.Fatal(err)
	}
	fmt.Fprint(conn, "GET /things/7 HTTP/1.1\r\nHost: bad_host!\r\nConnection: close\r\n\r\n")
	bad, err := http.ReadResponse(bufio.NewReader(conn), nil)
	conn.Close()
	if err != nil || bad.StatusCode != http.StatusBadRequest || h.rust.hits.Load() != 0 {
		t.Fatalf("a host that isn't a host name: %v %v, %d upstream hits", bad, err, h.rust.hits.Load())
	}

	small := newHarness(t, func(cfg *Config) { cfg.MaxBody = 1024 })
	response, _ := small.do("POST", "/things", strings.NewReader(strings.Repeat("x", 4096)), nil)
	if response.StatusCode != http.StatusRequestEntityTooLarge || len(small.php.forwards()) != 0 {
		t.Fatalf("a body over the limit: %d, %d forwards", response.StatusCode, len(small.php.forwards()))
	}
	chunked := struct{ io.Reader }{strings.NewReader(strings.Repeat("x", 4096))}
	response, _ = small.do("PUT", "/things/7", chunked, nil)
	if response.StatusCode == http.StatusOK {
		t.Fatalf("a chunked body over the limit reached the upstream: %d", response.StatusCode)
	}
}

func TestOnlyTrustedProxiesNameTheClient(t *testing.T) {
	h := newHarness(t, nil)
	h.do("GET", "/things/7", nil, http.Header{"X-Forwarded-For": {"203.0.113.9"}, "X-Forwarded-Proto": {"https"}})
	seen, _ := h.rust.seen()
	if seen.Header.Get("X-Forwarded-For") != "127.0.0.1" || seen.Header.Get("X-Forwarded-Proto") != "http" {
		t.Fatalf("an untrusted peer named the client: %v", seen.Header)
	}

	h = newHarness(t, func(cfg *Config) { cfg.TrustedProxies = []string{"127.0.0.1"} })
	h.do("GET", "/things/7", nil, http.Header{"X-Forwarded-For": {"198.51.100.1, 203.0.113.9"}, "X-Forwarded-Proto": {"https"}, "X-Forwarded-Host": {"app.example.com"}})
	seen, _ = h.rust.seen()
	if seen.Header.Get("X-Forwarded-For") != "203.0.113.9" || seen.Header.Get("X-Forwarded-Proto") != "https" || seen.Host != "app.example.com" {
		t.Fatalf("a trusted proxy's client: %v %v", seen.Host, seen.Header)
	}
	h.do("POST", "/things", nil, http.Header{"X-Forwarded-For": {"203.0.113.9"}, "X-Forwarded-Proto": {"https"}, "X-Forwarded-Host": {"app.example.com"}})
	f := h.php.forwards()[0]
	if f.Envelope["for"] != "203.0.113.9" || f.Envelope["proto"] != "https" || f.Envelope["host"] != "app.example.com" || f.Header.Get("X-Forwarded-For") != "" {
		t.Fatalf("php's envelope: %v %v", f.Envelope, f.Header)
	}
	if _, err := parseTrust([]string{"*"}); err == nil {
		t.Fatal("trusting everyone was accepted")
	}
}

func TestTheHealthEndpointIsOnlyLocalAndDirect(t *testing.T) {
	h := newHarness(t, nil)
	response, text := h.do("GET", HealthPath, nil, nil)
	if response.StatusCode != 200 || !strings.Contains(text, `"format":"cognate.routes/1"`) {
		t.Fatalf("%d %s", response.StatusCode, text)
	}
	h.do("GET", HealthPath, nil, http.Header{"X-Forwarded-For": {"203.0.113.9"}})
	if f := h.php.forwards(); len(f) != 1 || f[0].Target != HealthPath {
		t.Fatalf("a proxied health request wasn't routed: %v", f)
	}
}

func TestReplayIntake(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, ".cognate-diff-workdir"), []byte("x"), 0o600); err != nil {
		t.Fatal(err)
	}
	token := strings.Repeat("ab", 32)
	marker := filepath.Join(dir, ".cognate-diff-replay")
	content, _ := json.Marshal(map[string]string{"token": token, "workspace": dir})
	if err := os.WriteFile(marker, content, 0o600); err != nil {
		t.Fatal(err)
	}
	h := newHarness(t, func(cfg *Config) { cfg.Replay, cfg.ReplayMarker = true, marker })

	response, _ := h.do("GET", "/things/7", nil, http.Header{"X-Cognate-Replay-Act-As": {"web:1"}})
	if response.StatusCode != http.StatusForbidden || response.Header.Get("X-Cognate-Replay-Diff-Error") == "" {
		t.Fatalf("no token: %d %v", response.StatusCode, response.Header)
	}
	replay := http.Header{"X-Cognate-Replay-Token": {token}, "X-Cognate-Replay-Act-As": {"web:1"}, "X-Cognate-Replay-Now": {"2026-12-06T12:00:00.000000Z"}, "X-Cognate-Replay-Reconnect": {"1"}}
	response, _ = h.do("GET", "/things/7", nil, replay)
	seen, _ := h.rust.seen()
	if response.StatusCode != 200 || seen.Header.Get("X-Cognate-Replay-Act-As") != "web:1" || seen.Header.Get("X-Cognate-Replay-Reconnect") != "1" ||
		seen.Header.Get("X-Forwarded-For") != "" || response.Header.Get(HeaderServedBy) != "rust" {
		t.Fatalf("the upstream's replay: %d %v, served by %q", response.StatusCode, seen.Header, response.Header.Get(HeaderServedBy))
	}
	response, _ = h.do("POST", "/things", nil, replay)
	f := h.php.forwards()[0]
	r := f.Envelope["replay"].(map[string]any)
	if r["token"] != token || r["act_as"] != "web:1" || r["reconnect"] != true || f.Header.Get("X-Cognate-Replay-Act-As") != "" || response.Header.Get(HeaderServedBy) != "php; approx" && response.Header.Get(HeaderServedBy) != "php" {
		t.Fatalf("php's replay: %v %v %q", f.Envelope, f.Header, response.Header.Get(HeaderServedBy))
	}
	proxied := replay.Clone()
	proxied.Set("Via", "1.1 proxy")
	if response, _ := h.do("GET", "/things/7", nil, proxied); response.StatusCode != http.StatusForbidden {
		t.Fatalf("a proxied replay: %d", response.StatusCode)
	}

	if _, err := loadReplay(marker, "production"); err == nil {
		t.Fatal("replay mode in production")
	}
	os.Remove(filepath.Join(dir, ".cognate-diff-workdir"))
	if _, err := loadReplay(marker, "testing"); err == nil {
		t.Fatal("a marker outside a diff workspace")
	}
}

func TestWebSocketsAreTunnelledToTheirUpstream(t *testing.T) {
	h := newHarness(t, nil)
	h.rust.answer = func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Upgrade") != "websocket" {
			http.Error(w, "no upgrade", http.StatusBadRequest)

			return
		}
		conn, rw, err := http.NewResponseController(w).Hijack()
		if err != nil {
			return
		}
		defer conn.Close()
		rw.WriteString("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n")
		rw.Flush()
		line, _ := rw.ReadString('\n')
		rw.WriteString("echo " + line)
		rw.Flush()
	}
	conn, err := net.Dial("tcp", strings.TrimPrefix(h.server.URL, "http://"))
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	conn.SetDeadline(time.Now().Add(10 * time.Second))
	fmt.Fprint(conn, "GET /socket HTTP/1.1\r\nHost: example.com\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n")
	reader := bufio.NewReader(conn)
	response, err := http.ReadResponse(reader, nil)
	if err != nil || response.StatusCode != http.StatusSwitchingProtocols {
		t.Fatalf("%v %v", response, err)
	}
	fmt.Fprint(conn, "hello\n")
	line, _ := reader.ReadString('\n')
	if line != "echo hello\n" {
		t.Fatalf("through the tunnel: %q", line)
	}

	response2, _ := h.do("GET", "/php-socket", nil, http.Header{"Connection": {"Upgrade"}, "Upgrade": {"websocket"}})
	f := h.php.forwards()
	if response2.StatusCode != 200 || len(f) != 1 || f[0].Header.Get("Upgrade") != "" {
		t.Fatalf("a php-owned upgrade: %d %v", response2.StatusCode, f)
	}
}

func TestABadlySignedTableRefusesTheStart(t *testing.T) {
	path := filepath.Join(t.TempDir(), "routes.json")
	signed, err := Sign(compiledTable(t, testRoutes(), nil), SignOptions{Version: 1, IssuedAt: "x", Apps: testApps("http://127.0.0.1:1", "http://127.0.0.1:2")}, tableKey(t))
	if err != nil {
		t.Fatal(err)
	}
	os.WriteFile(path, signed, 0o600)
	_, err = New(Config{Table: path, AppKey: "base64:ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=", Timeout: time.Second, MaxBody: 1, ReplayMaxBody: 1})
	if err == nil || !strings.Contains(err.Error(), "signature") {
		t.Fatalf("a table under another APP_KEY: %v", err)
	}
	if _, err := New(Config{Table: filepath.Join(t.TempDir(), "missing.json"), AppKey: testAppKey}); err == nil {
		t.Fatal("a missing table")
	}
}

func TestConfigFromEnvRefusesWhatDoesntParse(t *testing.T) {
	env := map[string]string{"COGNATE_CONNECTOR_LISTEN": "127.0.0.1:0", "COGNATE_CONNECTOR_TABLE": "t.json", "APP_KEY": testAppKey, "COGNATE_CONNECTOR_TIMEOUT": "soon"}
	if _, err := ConfigFromEnv(func(k string) string { return env[k] }); err == nil {
		t.Fatal("a timeout that isn't a number")
	}
	env["COGNATE_CONNECTOR_TIMEOUT"] = "2.5"
	env["COGNATE_CONNECTOR_REPLAY"] = "yes"
	if _, err := ConfigFromEnv(func(k string) string { return env[k] }); err == nil {
		t.Fatal("a replay switch that isn't 1")
	}
	delete(env, "COGNATE_CONNECTOR_REPLAY")
	cfg, err := ConfigFromEnv(func(k string) string { return env[k] })
	if err != nil || cfg.Timeout != 2500*time.Millisecond {
		t.Fatalf("%+v %v", cfg, err)
	}
}

// A connection that breaks once the app has the request: the app may have done its work, so nothing sends the
// request again, whatever its method. net/http does, for a GET or an Idempotency-Key on a connection it has
// used before.
func TestARequestAnAppHasReadIsntSentAgain(t *testing.T) {
	h := newHarness(t, nil)
	var mu sync.Mutex
	var from []string
	h.rust.answer = func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		from = append(from, r.RemoteAddr)
		first := len(from) == 1
		mu.Unlock()
		if first {
			return
		}
		conn, _, err := http.NewResponseController(w).Hijack()
		if err != nil {
			t.Error(err)

			return
		}
		conn.Close()
	}
	for _, c := range []struct {
		method string
		header http.Header
	}{
		{"GET", nil},
		{"HEAD", nil},
		{"PUT", http.Header{"Idempotency-Key": {"k"}}},
	} {
		mu.Lock()
		from = nil
		mu.Unlock()
		if first, _ := h.do("GET", "/things/1", nil, nil); first.StatusCode != http.StatusOK {
			t.Fatalf("%s: the first request answers %d", c.method, first.StatusCode)
		}
		res, _ := h.do(c.method, "/things/2", nil, c.header)
		mu.Lock()
		if res.StatusCode != http.StatusBadGateway || len(from) != 2 {
			t.Errorf("%s: %d, and the app had %d requests", c.method, res.StatusCode, len(from))
		}
		if len(from) > 1 && from[0] != from[1] {
			t.Errorf("%s: the connection wasn't used again, so this tests nothing", c.method)
		}
		mu.Unlock()
	}
}

// The pool still holds: requests one after the other share a connection, to the app and to PHP.
func TestRequestsShareAConnection(t *testing.T) {
	h := newHarness(t, nil)
	var mu sync.Mutex
	from := map[string]map[string]bool{"app": {}, "php": {}}
	note := func(name string, server *httptest.Server) {
		inner := server.Config.Handler
		server.Config.Handler = http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			mu.Lock()
			from[name][r.RemoteAddr] = true
			mu.Unlock()
			inner.ServeHTTP(w, r)
		})
	}
	note("app", h.rust.server)
	note("php", h.php.server)
	for range 25 {
		for _, target := range []string{"/things/1", "/elsewhere"} {
			for _, method := range []string{"GET", "HEAD"} {
				if res, _ := h.do(method, target, nil, nil); res.StatusCode != http.StatusOK {
					t.Fatalf("%s %s: %d", method, target, res.StatusCode)
				}
			}
		}
	}
	mu.Lock()
	defer mu.Unlock()
	if len(from["app"]) != 1 || len(from["php"]) != 1 {
		t.Errorf("50 requests each came from %v", from)
	}
}

func TestTraceIsRefused(t *testing.T) {
	h := newHarness(t, nil)
	asked := 0
	h.rust.answer = func(http.ResponseWriter, *http.Request) { asked++ }
	res, _ := h.do("TRACE", "/things/1", nil, nil)
	if res.StatusCode != http.StatusMethodNotAllowed || asked > 0 {
		t.Errorf("%d, and the app had %d requests", res.StatusCode, asked)
	}
}
