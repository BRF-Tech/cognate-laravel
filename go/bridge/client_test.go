package bridge

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"reflect"
	"strings"
	"sync"
	"testing"
	"time"
)

var transports = []struct {
	name string
	unix bool
}{{"tcp", false}, {"unix", true}}

func TestCallsOverTCPAndAUnixSocket(t *testing.T) {
	for _, transport := range transports {
		t.Run(transport.name, func(t *testing.T) {
			s := newStandin(t, transport.unix)
			client := s.client(t, nil)
			ctx := context.Background()

			health, err := client.Health(ctx)
			if err != nil {
				t.Fatal(err)
			}
			if health.Protocol != Protocol || health.SessionCookie != "php_session" || health.MaxExecutionTime != 30 {
				t.Errorf("health %+v", health)
			}

			result, err := client.Call(ctx, "test", "echo", map[string]any{"title": "Ünïcode / \"quotes\" <b>", "n": 3}, &CallOptions{Schema: "sha256:standin"})
			if err != nil {
				t.Fatal(err)
			}
			if string(result) != `{"n":3,"title":"Ünïcode / \"quotes\" <b>"}` {
				t.Errorf("result %s", result)
			}

			echoed, err := client.CallAs[map[string]int](ctx, "test", "echo", json.RawMessage(`{"a":1}`), nil)
			if err != nil || echoed["a"] != 1 {
				t.Errorf("CallAs %v %v", echoed, err)
			}
			if _, err := client.CallAs[[]string](ctx, "test", "echo", nil, nil); err == nil {
				t.Error("CallAs decodes into the wrong type without an error")
			}

			calls := s.seen()
			call := calls[1]
			if call.Method != http.MethodPost || call.Target != "/_cognate-bridge/call" {
				t.Errorf("call %s %s", call.Method, call.Target)
			}
			if string(call.Body) != `{"service":"test","method":"echo","args":{"n":3,"title":"Ünïcode / \"quotes\" <b>"}}` {
				t.Errorf("body %s", call.Body)
			}
			for name, want := range map[string]string{
				"Content-Type":            "application/json",
				"Accept":                  "application/json",
				"User-Agent":              UserAgent,
				"X-Cognate-Bridge-Schema": "sha256:standin",
			} {
				if got := call.Header.Get(name); got != want {
					t.Errorf("%s: %q", name, got)
				}
			}
			if !strings.Contains(string(calls[2].Body), `"args":{"a":1}`) {
				t.Errorf("raw args %s", calls[2].Body)
			}
			if !strings.Contains(string(calls[3].Body), `"args":{}`) {
				t.Errorf("nil args are {}: %s", calls[3].Body)
			}
			if calls[0].Method != http.MethodGet || len(calls[0].Body) != 0 || calls[0].Header.Get("Content-Type") != "" {
				t.Errorf("health %s %q", calls[0].Method, calls[0].Body)
			}
		})
	}
}

func TestTheHostHeader(t *testing.T) {
	var hosts []string
	var mu sync.Mutex
	unix := newStandin(t, true)
	unix.call = func(w http.ResponseWriter, r *http.Request, _ map[string]json.RawMessage, _ int) {
		mu.Lock()
		hosts = append(hosts, r.Host)
		mu.Unlock()
		unix.answer(w, r.Header.Get(HeaderNonce), http.StatusOK, `{"ok":true,"result":null}`)
	}
	ctx := context.Background()
	if _, err := unix.client(t, func(cfg *Config) { cfg.Host = "php.internal" }).Call(ctx, "x", "y", nil, nil); err != nil {
		t.Fatal(err)
	}
	tcp := newStandin(t, false)
	tcp.call = func(w http.ResponseWriter, r *http.Request, _ map[string]json.RawMessage, _ int) {
		mu.Lock()
		hosts = append(hosts, r.Host)
		mu.Unlock()
		tcp.answer(w, r.Header.Get(HeaderNonce), http.StatusOK, `{"ok":true,"result":null}`)
	}
	if _, err := tcp.client(t, nil).Call(ctx, "x", "y", nil, nil); err != nil {
		t.Fatal(err)
	}

	if hosts[0] != "php.internal" || hosts[1] != strings.TrimPrefix(tcp.url, "http://") {
		t.Errorf("hosts %v", hosts)
	}
}

func TestPhpErrorsAreTypedErrors(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, nil)
	ctx := context.Background()

	_, err := client.Call(ctx, "test", "fail", nil, nil)
	php, ok := errors.AsType[*PhpError](err)
	if !ok {
		t.Fatalf("%T %v", err, err)
	}
	if php.Status != 500 || php.Code != "application_error" || php.Exception != "RuntimeException" || php.TraceID != "t-1" || php.Details != nil {
		t.Errorf("%+v", php)
	}
	if err.Error() != "bridge: the PHP app answered 500 `application_error`: The method threw an exception. (RuntimeException) [trace t-1]" {
		t.Errorf("message %q", err.Error())
	}
	// The PHP method threw: 500 in the Go app, as if it had thrown there (decision 3 of
	// docs/bridge-peers.md; it was 502).
	if Code(err) != "application_error" || Status(err) != 500 || IsTransient(err) || php.StatusCode() != http.StatusInternalServerError {
		t.Error("helpers")
	}

	_, err = client.Call(ctx, "test", "invalid", nil, nil)
	if php, ok := errors.AsType[*PhpError](err); !ok || php.Status != 422 || string(php.Details) != `{"title":["The title field is required."]}` || php.StatusCode() != http.StatusBadGateway {
		t.Errorf("validation_failed: %v", err)
	}

	_, err = client.Call(ctx, "test", "missing", nil, nil)
	if Code(err) != "not_exposed" || Status(err) != 404 || err.(*PhpError).StatusCode() != http.StatusBadGateway {
		t.Errorf("not_exposed: %v", err)
	}
}

func TestUnsignedAndForgedAnswersAreFailures(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, nil)
	ctx := context.Background()

	s.unsigned.Store(true)
	if _, err := client.Call(ctx, "test", "echo", nil, nil); !isInvalid(err, "isn't signed") {
		t.Errorf("unsigned 200: %v", err)
	}
	// An unsigned error answer is a refusal before verification: an error, never a result.
	if _, err := client.Call(ctx, "test", "fail", nil, nil); Code(err) != "application_error" {
		t.Errorf("unsigned 500: %v", err)
	}
	s.unsigned.Store(false)

	s.forged.Store(true)
	if _, err := client.Call(ctx, "test", "echo", nil, nil); !isInvalid(err, "doesn't match") {
		t.Errorf("signed with another key: %v", err)
	}
	if _, err := client.Call(ctx, "test", "fail", nil, nil); !isInvalid(err, "doesn't match") {
		t.Errorf("an error signed with another key: %v", err)
	}
	s.forged.Store(false)

	// Signed for another nonce, and for another body.
	s.call = func(w http.ResponseWriter, r *http.Request, _ map[string]json.RawMessage, _ int) {
		w.Header().Set(HeaderSignature, s.key.Sign(ResponsePayload("another-nonce-0000", 200, []byte(`{"ok":true,"result":1}`))))
		w.Write([]byte(`{"ok":true,"result":1}`))
	}
	if _, err := client.Call(ctx, "test", "x", nil, nil); !isInvalid(err, "doesn't match") {
		t.Errorf("another nonce: %v", err)
	}
	s.call = func(w http.ResponseWriter, r *http.Request, _ map[string]json.RawMessage, _ int) {
		w.Header().Set(HeaderSignature, s.key.Sign(ResponsePayload(r.Header.Get(HeaderNonce), 200, []byte(`{"ok":true,"result":1}`))))
		w.Write([]byte(`{"ok":true,"result":2}`))
	}
	if _, err := client.Call(ctx, "test", "x", nil, nil); !isInvalid(err, "doesn't match") {
		t.Errorf("another body: %v", err)
	}

	// A signed answer that isn't the bridge's JSON, and a gateway error without a body.
	s.call = func(w http.ResponseWriter, r *http.Request, _ map[string]json.RawMessage, _ int) {
		s.answer(w, r.Header.Get(HeaderNonce), 200, `<html>not the bridge</html>`)
	}
	if _, err := client.Call(ctx, "test", "x", nil, nil); !isInvalid(err, "without a bridge body") {
		t.Errorf("HTML: %v", err)
	}
	s.call = func(w http.ResponseWriter, _ *http.Request, _ map[string]json.RawMessage, _ int) {
		w.WriteHeader(http.StatusBadGateway)
	}
	if _, err := client.Call(ctx, "test", "x", nil, nil); !isTransport(err) {
		t.Errorf("502 without a body: %v", err)
	}
	s.call = func(w http.ResponseWriter, r *http.Request, _ map[string]json.RawMessage, _ int) {
		s.answer(w, r.Header.Get(HeaderNonce), 200, `{"ok":false,"error":{"code":"x"}}`)
	}
	if _, err := client.Call(ctx, "test", "x", nil, nil); !isInvalid(err, "mismatched") {
		t.Errorf("a 200 error envelope: %v", err)
	}

	// The real refusals of an unsigned request, as PHP answers them.
	other, _ := New(DefaultConfig(s.url), otherAppKey)
	if _, err := other.Health(ctx); Code(err) != "signature_invalid" || Status(err) != 401 {
		t.Errorf("another key: %v", err)
	}
}

func isInvalid(err error, reason string) bool {
	invalid, ok := errors.AsType[*InvalidResponseError](err)

	return ok && strings.Contains(invalid.Reason, reason)
}

func isTransport(err error) bool {
	_, ok := errors.AsType[*TransportError](err)

	return ok
}

func TestTimeouts(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.Timeout = 150 * time.Millisecond })
	ctx := context.Background()

	started := time.Now()
	_, err := client.Call(ctx, "test", "sleep", map[string]int{"ms": 600}, nil)
	timeout, ok := errors.AsType[*TimeoutError](err)
	if !ok || timeout.Queued || timeout.After != 150*time.Millisecond {
		t.Fatalf("%T %v", err, err)
	}
	if elapsed := time.Since(started); elapsed > 500*time.Millisecond {
		t.Errorf("took %s", elapsed)
	}
	if s.attempts("call") != 1 {
		t.Errorf("a call that isn't idempotent was repeated: %d", s.attempts("call"))
	}

	// An idempotent call is repeated after a timeout; a per-call timeout overrides the client's.
	_, err = client.Call(ctx, "test", "sleep", map[string]int{"ms": 600}, &CallOptions{Idempotent: true, Timeout: 50 * time.Millisecond})
	if timeout, ok := errors.AsType[*TimeoutError](err); !ok || timeout.After != 50*time.Millisecond {
		t.Errorf("%v", err)
	}
	if got := s.attempts("call"); got != 1+3 {
		t.Errorf("attempts %d, want 3 more", got)
	}

	// The caller's own cancellation is returned as it is.
	cancelled, cancel := context.WithCancel(ctx)
	cancel()
	if _, err := client.Call(cancelled, "test", "echo", nil, nil); !errors.Is(err, context.Canceled) {
		t.Errorf("cancelled: %v", err)
	}
}

func TestConcurrencyIsLimited(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.MaxConcurrency = 2 })
	ctx := context.Background()

	// Every call starts before any is awaited.
	errs := make(chan error, 6)
	for range 6 {
		go func() {
			_, err := client.Call(ctx, "test", "sleep", map[string]int{"ms": 150}, nil)
			errs <- err
		}()
	}
	for range 6 {
		if err := <-errs; err != nil {
			t.Error(err)
		}
	}

	if got := s.maxActive.Load(); got != 2 {
		t.Errorf("PHP saw %d calls at once, want 2", got)
	}
}

func TestACallThatGetsNoSlotFailsInTheQueue(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) {
		cfg.MaxConcurrency = 1
		cfg.QueueTimeout = 50 * time.Millisecond
	})
	ctx := context.Background()

	first := make(chan error, 1)
	go func() {
		_, err := client.Call(ctx, "test", "sleep", map[string]int{"ms": 400}, nil)
		first <- err
	}()
	for s.active.Load() == 0 {
		time.Sleep(5 * time.Millisecond)
	}

	_, err := client.Call(ctx, "test", "echo", nil, &CallOptions{Idempotent: true})
	timeout, ok := errors.AsType[*TimeoutError](err)
	if !ok || !timeout.Queued || IsTransient(err) {
		t.Errorf("%T %v", err, err)
	}
	if err := <-first; err != nil {
		t.Error(err)
	}
	if got := s.attempts("call"); got != 1 {
		t.Errorf("PHP saw %d calls, want 1", got)
	}
}

func TestOnlyIdempotentCallsAreRetried(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, nil)
	ctx := context.Background()

	if _, err := client.Call(ctx, "test", "unavailable", nil, nil); Status(err) != 503 || !IsTransient(err) {
		t.Errorf("%v", err)
	}
	if got := s.attempts("call"); got != 1 {
		t.Errorf("not idempotent: %d attempts", got)
	}

	if _, err := client.Call(ctx, "test", "unavailable", nil, &CallOptions{Idempotent: true}); Status(err) != 503 {
		t.Errorf("%v", err)
	}
	if _, err := client.Call(ctx, "test", "unavailable", nil, &CallOptions{IdempotencyKey: "order-7"}); Status(err) != 503 {
		t.Errorf("%v", err)
	}
	calls := s.seen()
	if len(calls) != 1+3+3 {
		t.Fatalf("attempts %d, want 7", len(calls))
	}
	nonces := map[string]bool{}
	for _, call := range calls {
		nonces[call.Header.Get(HeaderNonce)] = true
	}
	if len(nonces) != 7 {
		t.Error("each attempt has a new nonce")
	}
	for _, call := range calls[4:] {
		if call.Header.Get(HeaderIdempotencyKey) != "order-7" {
			t.Error("each attempt carries the Idempotency-Key")
		}
	}

	// A dropped connection is retried for an idempotent call.
	s.mu.Lock()
	s.requests = nil
	s.mu.Unlock()
	result, err := client.Call(ctx, "test", "flaky", nil, &CallOptions{Idempotent: true})
	if err != nil || string(result) != `"third time"` {
		t.Errorf("%s %v", result, err)
	}
	s.mu.Lock()
	s.requests = nil
	s.mu.Unlock()
	if _, err := client.Call(ctx, "test", "flaky", nil, nil); !isTransport(err) {
		t.Errorf("a dropped connection: %T %v", err, err)
	}
	if got := s.attempts("call"); got != 1 {
		t.Errorf("not idempotent: %d attempts", got)
	}
	if backoff(1) != 100*time.Millisecond || backoff(2) != 200*time.Millisecond || backoff(10) != time.Second {
		t.Error("backoff")
	}
}

func TestTheResponseLimit(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.MaxResponse = 1024 })
	ctx := context.Background()

	if _, err := client.Call(ctx, "test", "big", map[string]int{"bytes": 2000}, nil); !isInvalid(err, "larger than 1024 bytes") {
		t.Errorf("%v", err)
	}
	if result, err := client.Call(ctx, "test", "big", map[string]int{"bytes": 900}, nil); err != nil || len(result) != 902 {
		t.Errorf("%d %v", len(result), err)
	}
}

func TestPooledConnectionsAreReused(t *testing.T) {
	for _, pool := range []bool{true, false} {
		s := newStandin(t, false)
		client := s.client(t, func(cfg *Config) { cfg.Pool = pool })
		for range 10 {
			if _, err := client.Call(context.Background(), "test", "echo", nil, nil); err != nil {
				t.Fatal(err)
			}
		}
		want := int32(1)
		if !pool {
			want = 10
		}
		if got := s.conns.Load(); got != want {
			t.Errorf("pool %v: %d connections, want %d", pool, got, want)
		}
	}
}

func TestAuthUserSendsOnlyThePhpCookies(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.Guard = "web" })
	ctx := context.Background()
	id := strings.Repeat("a", 40)
	recaller := "remember_web_" + strings.Repeat("0a", 20)

	cookies := ParseCookies("go_session=abc; php_session=good; XSRF-TOKEN=x; " + id + "=%7B%22data%22%3A%22a%3Bb%22%7D; " + recaller + "=1%7Ctoken%7Chash; remember_me=1; php_session=later")
	user, err := client.AuthUser(ctx, cookies, nil)
	if err != nil {
		t.Fatal(err)
	}

	request := s.seen()[1]
	var body struct {
		Cookies map[string]string `json:"cookies"`
		Guard   string            `json:"guard"`
	}
	json.Unmarshal(request.Body, &body)
	want := map[string]string{"php_session": "good", id: `{"data":"a;b"}`, recaller: "1|token|hash"}
	if len(body.Cookies) != 3 || body.Cookies["php_session"] != want["php_session"] || body.Cookies[id] != want[id] || body.Cookies[recaller] != want[recaller] || body.Guard != "web" {
		t.Errorf("sent %s", request.Body)
	}

	if user.Type != "user" || user.ID != "7" || string(user.RawID) != "7" || user.Via != "session" {
		t.Errorf("user %+v", user)
	}
	if name, ok := user.Attribute[string]("name"); !ok || name != "Ada" {
		t.Errorf("name %q", name)
	}
	if age, ok := user.Attribute[int]("age"); !ok || age != 36 {
		t.Errorf("age %d", age)
	}
	if _, ok := user.Attribute[int]("name"); ok {
		t.Error("a name isn't an int")
	}
	if _, ok := user.Attribute[string]("password"); ok {
		t.Error("a missing attribute")
	}
	if n, ok := user.IntID(); !ok || n != 7 {
		t.Errorf("IntID %d", n)
	}
	if encoded := mustJSON(t, user); encoded != `{"type":"user","id":7,"attributes":{"age":36,"email":"ada@example.test","name":"Ada"},"via":"session"}` {
		t.Errorf("JSON %s", encoded)
	}
	if acting := mustJSON(t, As(user)); acting != `{"id":7}` {
		t.Errorf("acting_as %s", acting)
	}

	// A guest: PHP says null; no PHP cookie at all: no call.
	if user, err := client.AuthUser(ctx, ParseCookies("php_session=stale"), nil); err != nil || user != nil {
		t.Errorf("guest %v %v", user, err)
	}
	before := len(s.seen())
	if user, err := client.AuthUser(ctx, ParseCookies("go_session=abc; XSRF-TOKEN=x"), nil); err != nil || user != nil {
		t.Errorf("no cookie %v %v", user, err)
	}
	if len(s.seen()) != before {
		t.Error("a request without a PHP cookie reached PHP")
	}
	if s.healthCalls.Load() != 1 {
		t.Errorf("health read %d times for the cookie name", s.healthCalls.Load())
	}

	// A replay's act-as goes in the signed body, even without a cookie.
	if _, err := client.AuthUser(ctx, nil, &UserOptions{Guard: "admin", Replay: &ReplayActAs{ActAs: "admin:3", Token: "replay-token"}}); err != nil {
		t.Fatal(err)
	}
	last := s.seen()[len(s.seen())-1]
	if string(last.Body) != `{"cookies":{},"guard":"admin","replay":{"act_as":"admin:3","token":"replay-token"}}` {
		t.Errorf("replay body %s", last.Body)
	}

	// A failure is an error, never a guest.
	s.unsigned.Store(true)
	if user, err := client.AuthUser(ctx, ParseCookies("php_session=good"), nil); err == nil || user != nil {
		t.Errorf("failure %v %v", user, err)
	}
}

func TestSessionWrite(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.SessionCookie = "php_session" })
	ctx := context.Background()
	id := strings.Repeat("Z", 40)
	var mu sync.Mutex
	status := http.StatusOK
	answer := `{"cookie":{"name":"php_session","header":"php_session=` + id + `; expires=Sat, 05 Dec 2026 12:00:00 GMT; Max-Age=7200; path=/; httponly; samesite=lax"}}`
	s.sessionWrite = func(w http.ResponseWriter, nonce string, _ []byte) {
		mu.Lock()
		defer mu.Unlock()
		if status != http.StatusOK {
			s.answer(w, nonce, status, `{"ok":false,"error":{"code":"unavailable","message":"x"}}`)

			return
		}
		s.answer(w, nonce, http.StatusOK, `{"ok":true,"result":`+answer+`}`)
	}
	set := func(newStatus int, newAnswer string) {
		mu.Lock()
		status, answer = newStatus, newAnswer
		mu.Unlock()
	}

	written, err := client.SessionWrite(ctx, ParseCookies("php_session=enc; other=1"),
		Put("shift_desk", map[string]any{"desk": 7}), Put("note", nil), Forget("a", "b"), Regenerate(false), Migrate(true))
	if err != nil {
		t.Fatal(err)
	}
	if got := string(s.seen()[0].Body); got != `{"cookies":{"php_session":"enc"},"ops":[{"op":"put","key":"shift_desk","value":{"desk":7}},{"op":"put","key":"note","value":null},{"op":"forget","keys":["a","b"]},{"op":"regenerate","destroy":false},{"op":"migrate","destroy":true}]}` {
		t.Errorf("body %s", got)
	}
	cookie, err := written.Cookie.Cookie()
	if err != nil || cookie.Name != "php_session" || cookie.Value != id || cookie.Path != "/" || !cookie.HttpOnly || cookie.MaxAge != 7200 {
		t.Errorf("cookie %+v %v", cookie, err)
	}
	if _, err := (SessionOp{}).MarshalJSON(); err == nil {
		t.Error("a zero SessionOp encodes")
	}

	for _, bad := range []string{
		`{"cookie":{"name":"other","header":"other=` + id + `"}}`,
		`{"cookie":{"name":"php_session","header":"php_session=short"}}`,
		`{"cookie":{"name":"php_session","header":"other=` + id + `"}}`,
	} {
		set(http.StatusOK, bad)
		if _, err := client.SessionWrite(ctx, nil, Forget("a")); !isInvalid(err, "") {
			t.Errorf("%s: %v", bad, err)
		}
	}
	set(http.StatusOK, `{"cookie":null}`)
	if written, err := client.SessionWrite(ctx, nil, Forget("a")); err != nil || written.Cookie != nil {
		t.Errorf("%v %v", written, err)
	}

	// Never repeated, since a timeout may mean PHP saved it.
	set(http.StatusServiceUnavailable, "")
	before := len(s.seen())
	if _, err := client.SessionWrite(ctx, nil, Put("a", 1)); Status(err) != 503 {
		t.Errorf("%v", err)
	}
	if len(s.seen()) != before+1 {
		t.Error("a session write was repeated")
	}
}

// sessionTouchAnswer is a session/touch answer for an existing session with Laravel 13's
// default config/session.php.
const sessionTouchAnswer = `{"id":"` + "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCd" + `","token":"csrf-token-of-the-php-session-0000000000","started":false,"config":{"cookie":"php_session","lifetime":120,"expire_on_close":false,"path":"/","domain":null,"secure":null,"http_only":true,"same_site":"lax","partitioned":false},"xsrf":true}`

func TestSessionTouch(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.SessionCookie = "php_session" })
	ctx := context.Background()
	var mu sync.Mutex
	status := http.StatusOK
	answer := sessionTouchAnswer
	s.sessionTouch = func(w http.ResponseWriter, nonce string, _ []byte) {
		mu.Lock()
		defer mu.Unlock()
		if status != http.StatusOK {
			s.answer(w, nonce, status, `{"ok":false,"error":{"code":"unavailable","message":"x"}}`)

			return
		}
		s.answer(w, nonce, http.StatusOK, `{"ok":true,"result":`+answer+`}`)
	}
	set := func(newStatus int, newAnswer string) {
		mu.Lock()
		status, answer = newStatus, newAnswer
		mu.Unlock()
	}

	route := "desk.remember"
	previous := &PreviousURL{URL: "http://localhost/desk/remember/ada", Route: &route}
	touched, err := client.SessionTouch(ctx, ParseCookies("php_session=enc; other=1"), previous, false)
	if err != nil {
		t.Fatal(err)
	}
	if got := string(s.seen()[0].Body); got != `{"cookies":{"php_session":"enc"},"previous":{"url":"http://localhost/desk/remember/ada","route":"desk.remember"}}` {
		t.Errorf("body %s", got)
	}
	want := SessionTouched{
		ID:    "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCd",
		Token: "csrf-token-of-the-php-session-0000000000",
		XSRF:  true,
	}
	wantConfig := SessionConfig{
		Cookie:   "php_session",
		Lifetime: 120,
		Path:     "/",
		HTTPOnly: true,
		SameSite: "lax",
	}
	if touched.Config == nil || *touched.Config != wantConfig {
		t.Errorf("config %+v", touched.Config)
	}
	touched.Config = nil
	if !reflect.DeepEqual(*touched, want) {
		t.Errorf("touched %+v", *touched)
	}

	// A visitor without cookies still gets a session: PHP starts one.
	if _, err := client.SessionTouch(ctx, nil, nil, false); err != nil {
		t.Error(err)
	}
	if got := string(s.seen()[1].Body); got != `{"cookies":{},"previous":null}` {
		t.Errorf("body without cookies %s", got)
	}

	// A null driver: no session, nothing to check (the PHP side's answer, SessionToucher.php:65).
	set(http.StatusOK, `{"id":null,"token":null,"started":false,"config":null,"xsrf":false}`)
	if touched, err := client.SessionTouch(ctx, nil, nil, false); err != nil || touched.Config != nil || touched.ID != "" || touched.Token != "" {
		t.Errorf("null driver %+v %v", touched, err)
	}

	for _, bad := range []string{
		`{"id":"short","token":"t","config":{"cookie":"php_session","lifetime":120}}`,
		`{"id":"AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCd","token":"t","config":{"cookie":"other","lifetime":120}}`,
		`{"id":"AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCd","token":null,"config":{"cookie":"php_session","lifetime":120}}`,
		`{"id":"AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCd","token":"t","config":{"cookie":"php_session","lifetime":-1}}`,
		`[]`,
	} {
		set(http.StatusOK, bad)
		if _, err := client.SessionTouch(ctx, nil, nil, false); !isInvalid(err, "") {
			t.Errorf("%s: %v", bad, err)
		}
	}

	// PHP's flash: an aged one is reported; a peek sends peek_flash and a pending flash comes
	// alone (Rust's a_pending_flash_comes_alone).
	consumed := strings.Replace(sessionTouchAnswer, `"xsrf":true}`, `"xsrf":true,"flash_consumed":true,"flash_pending":false}`, 1)
	set(http.StatusOK, consumed)
	if touched, err := client.SessionTouch(ctx, nil, nil, false); err != nil || !touched.FlashConsumed || touched.FlashPending {
		t.Errorf("an aged flash: %+v %v", touched, err)
	}
	if touched, err := client.SessionTouch(ctx, nil, nil, false); err != nil || touched.FlashPending {
		t.Errorf("an answer from before the field: %+v %v", touched, err)
	}
	pending := `{"id":null,"token":null,"started":false,"config":null,"xsrf":false,"flash_consumed":false,"flash_pending":true}`
	set(http.StatusOK, pending)
	n := len(s.seen())
	touched, err = client.SessionTouch(ctx, ParseCookies("php_session=enc"), nil, true)
	if err != nil || !touched.FlashPending || touched.Config != nil || touched.ID != "" {
		t.Errorf("a pending flash: %+v %v", touched, err)
	}
	if got := string(s.seen()[n].Body); got != `{"cookies":{"php_session":"enc"},"previous":null,"peek_flash":true}` {
		t.Errorf("a peek's body %s", got)
	}
	for _, bad := range []string{
		`{"id":"AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCd","token":"AbCdEfGhIjKlMnOpQrStUvWxYz0123456789AbCd","config":null,"flash_pending":true}`,
		`{"id":null,"token":null,"config":null,"started":true,"flash_pending":true}`,
		`{"id":null,"token":null,"config":null,"flash_consumed":true,"flash_pending":true}`,
		`{"id":null,"token":null,"config":null,"xsrf":true,"flash_pending":true}`,
		`{"id":null,"token":null,"config":{"cookie":"php_session","lifetime":120},"flash_pending":true}`,
	} {
		set(http.StatusOK, bad)
		if _, err := client.SessionTouch(ctx, nil, nil, true); !isInvalid(err, "pending flash") {
			t.Errorf("%s: %v", bad, err)
		}
	}

	// Never repeated, since a timeout may mean PHP saved the session.
	set(http.StatusServiceUnavailable, "")
	before := len(s.seen())
	if _, err := client.SessionTouch(ctx, nil, nil, false); Status(err) != 503 {
		t.Errorf("%v", err)
	}
	if len(s.seen()) != before+1 {
		t.Error("a session touch was repeated")
	}
}

func TestContexts(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, nil)
	ctx := context.Background()

	tenant, err := client.ResolveContext(ctx, "tenant", "domain", "acme.example.test")
	if err != nil || tenant == nil || tenant.Name != "tenant" || tenant.ID != "acme" || string(tenant.Data["schema"]) != `"tenant_acme"` {
		t.Fatalf("%+v %v", tenant, err)
	}
	if nobody, err := client.ResolveContext(ctx, "tenant", "domain", "nowhere.example.test"); err != nil || nobody != nil {
		t.Errorf("%+v %v", nobody, err)
	}

	inTenant := InContext(ctx, tenant)
	client.Call(inTenant, "test", "echo", nil, nil)
	client.Call(inTenant, "test", "echo", nil, &CallOptions{Context: map[string]string{"tenant": "other", "region": "eu"}, ActingAs: AsID("web", 7)})
	client.Call(ctx, "test", "echo", nil, nil)

	calls := s.seen()
	bodies := []string{string(calls[len(calls)-3].Body), string(calls[len(calls)-2].Body), string(calls[len(calls)-1].Body)}
	want := []string{
		`{"service":"test","method":"echo","args":{},"context":{"tenant":"acme"}}`,
		`{"service":"test","method":"echo","args":{},"context":{"region":"eu","tenant":"other"},"acting_as":{"guard":"web","id":7}}`,
		`{"service":"test","method":"echo","args":{}}`,
	}
	for i := range want {
		if bodies[i] != want[i] {
			t.Errorf("call %d: %s", i, bodies[i])
		}
	}
	if len(ContextsOf(ctx)) != 0 || ContextsOf(inTenant)["tenant"] != "acme" {
		t.Error("ContextsOf")
	}
	outside := WithoutContext(InContext(inTenant, &PhpContext{Name: "region", ID: "eu"}), "tenant")
	if got := ContextsOf(outside); len(got) != 1 || got["region"] != "eu" || ContextsOf(inTenant)["tenant"] != "acme" {
		t.Errorf("WithoutContext: %v", got)
	}
}

func TestTheBootCheck(t *testing.T) {
	s := newStandin(t, false)
	ctx := context.Background()

	if _, err := s.client(t, nil).Check(ctx, Expect{SchemaDigest: "sha256:standin", SessionCookie: "go_session"}); err != nil {
		t.Error(err)
	}
	for name, check := range map[string]func() error{
		"another digest": func() error {
			_, err := s.client(t, nil).Check(ctx, Expect{SchemaDigest: "sha256:other"})
			return err
		},
		"the same cookie": func() error {
			_, err := s.client(t, nil).Check(ctx, Expect{SessionCookie: "php_session"})
			return err
		},
		"a timeout as long as PHP's": func() error {
			_, err := s.client(t, func(cfg *Config) { cfg.Timeout = 30 * time.Second }).Check(ctx, Expect{})
			return err
		},
	} {
		if _, ok := errors.AsType[*ConfigError](check()); !ok {
			t.Errorf("%s: no ConfigError", name)
		}
	}
	if _, err := New(DefaultConfig("http://127.0.0.1:1"), testAppKey); err != nil {
		t.Error(err)
	}
	unreachable, _ := New(DefaultConfig("http://127.0.0.1:1"), testAppKey)
	if _, err := unreachable.Health(ctx); !isTransport(err) {
		t.Errorf("unreachable: %T %v", err, err)
	}
}
