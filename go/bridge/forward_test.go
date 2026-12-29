package bridge

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

// browser returns a request as the app's server received it from a browser.
func browser(method, target string, body io.Reader) *http.Request {
	request := httptest.NewRequest(method, target, body)
	request.Header.Del("User-Agent")

	return request
}

var visitor = ClientInfo{IP: "203.0.113.9", Secure: true, Host: "app.example.com"}

func TestForwardSignsTheEnvelopeAndDropsWhatPhpMustNotSee(t *testing.T) {
	for _, transport := range transports {
		t.Run(transport.name, func(t *testing.T) {
			s := newStandin(t, transport.unix)
			client := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/admin"} })

			request := browser("GET", "/admin/users?page=2&q=a%20b", nil)
			for name, value := range map[string]string{
				"Cookie":                  "php_session=eyJpdiI6%3D%3D; other=1",
				"Accept-Encoding":         "gzip, br",
				"Accept":                  "text/html",
				"X-Forwarded-For":         "198.51.100.1",
				"X-Forwarded-Host":        "evil.example",
				"Forwarded":               "for=198.51.100.1",
				"X-Real-Ip":               "198.51.100.1",
				"Cf-Connecting-Ip":        "198.51.100.1",
				"Connection":              "keep-alive, X-Custom-Hop",
				"X-Custom-Hop":            "hop",
				"X-Cognate-Replay-Act-As": "web:1",
				"X-Cognate-Anything":      "x",
				"Keep-Alive":              "timeout=5",
				"Te":                      "trailers",
				"Upgrade":                 "websocket",
				"Proxy-Authorization":     "Basic x",
				"X-Csrf-Token":            "token",
				"X-Livewire":              "1",
			} {
				request.Header.Set(name, value)
			}
			request.Host = "evil.example"

			answer, err := client.Forward(context.Background(), request, visitor)
			if err != nil {
				t.Fatal(err)
			}
			body, _ := io.ReadAll(answer.Body)
			answer.Body.Close()
			if answer.Status != 200 || string(body) != "forwarded" {
				t.Errorf("%d %s", answer.Status, body)
			}

			sent := s.seen()[0]
			if sent.Method != "GET" || sent.Target != "/admin/users?page=2&q=a%20b" {
				t.Errorf("%s %s", sent.Method, sent.Target)
			}
			if got := envelopeOf(t, sent); got != `{"context":{},"for":"203.0.113.9","host":"app.example.com","length":null,"proto":"https"}` {
				t.Errorf("envelope %s", got)
			}
			for _, kept := range []string{"Cookie", "Accept-Encoding", "Accept", "X-Csrf-Token", "X-Livewire"} {
				if sent.Header.Get(kept) != request.Header.Get(kept) {
					t.Errorf("%s: %q", kept, sent.Header.Get(kept))
				}
			}
			for _, dropped := range []string{"X-Forwarded-For", "X-Forwarded-Host", "Forwarded", "X-Real-Ip", "Cf-Connecting-Ip", "X-Custom-Hop", "X-Cognate-Replay-Act-As", "X-Cognate-Anything", "Keep-Alive", "Te", "Upgrade", "Proxy-Authorization", "User-Agent", "Content-Length", "Transfer-Encoding"} {
				if _, there := sent.Header[dropped]; there {
					t.Errorf("%s reached PHP: %q", dropped, sent.Header.Get(dropped))
				}
			}
		})
	}
}

func TestForwardKeepsEverySetCookieAndStripsTheSignature(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/admin"} })
	s.forward = func(w http.ResponseWriter, _ *http.Request, nonce string) {
		header := w.Header()
		header.Add("Set-Cookie", "XSRF-TOKEN=a%3D%3D; path=/; samesite=lax")
		header.Add("Set-Cookie", "php_session=b%3D%3D; path=/; httponly; samesite=lax")
		header.Add("Set-Cookie", "example_seen=yes; path=/")
		header.Set("Location", "http://app.example.com/admin/counter")
		header.Set("Connection", "X-Hop")
		header.Set("X-Hop", "1")
		header.Set("Content-Type", "text/html; charset=UTF-8")
		header.Set("X-Cognate-Directive", "for-the-connector")
		s.signForward(w, nonce, http.StatusFound)
	}

	answer, err := client.Forward(context.Background(), browser("GET", "/admin/go", nil), visitor)
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()

	if answer.Status != http.StatusFound || answer.Header.Get("Location") != "http://app.example.com/admin/counter" {
		t.Errorf("%d %v", answer.Status, answer.Header)
	}
	if cookies := answer.Header.Values("Set-Cookie"); len(cookies) != 3 || cookies[1] != "php_session=b%3D%3D; path=/; httponly; samesite=lax" {
		t.Errorf("Set-Cookie %q", cookies)
	}
	if answer.Header.Get("X-Cognate-Directive") != "for-the-connector" {
		t.Errorf("the connector's directive was dropped: %v", answer.Header)
	}
	for _, gone := range []string{HeaderSignature, "X-Cognate-Replay-Debug", "X-Hop", "Connection"} {
		if answer.Header.Get(gone) != "" {
			t.Errorf("%s reached the browser", gone)
		}
	}
}

func TestForwardRefusesBeforeSendingAnything(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) {
		cfg.Forward = []string{"/admin"}
		cfg.ForwardMaxBody = 1024
	})
	ctx := context.Background()

	for target, want := range map[string]int{
		"/administrator":                 404,
		"/":                              404,
		"/other/admin":                   404,
		"/admin/../_cognate-bridge/call": 400,
		"/admin/%2e%2E/x":                400,
		"/admin/%2E/x":                   400,
		"/admin/./x":                     400,
		"/admin/a%2F..%2Fb":              400,
	} {
		_, err := client.Forward(ctx, browser("GET", target, nil), visitor)
		refused, ok := errors.AsType[*RefusedError](err)
		if !ok || refused.Status != want || refused.StatusCode() != want {
			t.Errorf("%s: %v", target, err)
		}
	}

	large := browser("POST", "/admin/upload", bytes.NewReader(make([]byte, 2048)))
	if _, err := client.Forward(ctx, large, visitor); !isRefused(err, 413) {
		t.Errorf("a body with a length over the limit: %v", err)
	}
	chunked := browser("POST", "/admin/upload", io.MultiReader(bytes.NewReader(make([]byte, 2048))))
	chunked.ContentLength, chunked.TransferEncoding = -1, []string{"chunked"}
	if _, err := client.Forward(ctx, chunked, visitor); !isRefused(err, 413) {
		t.Errorf("a chunked body over the limit: %v", err)
	}

	if len(s.seen()) != 0 {
		t.Errorf("PHP saw %d requests", len(s.seen()))
	}

	answer, err := client.Forward(ctx, browser("GET", "/admin/.well-known/x", nil), visitor)
	if err != nil {
		t.Fatalf("a dotted name isn't a dot segment: %v", err)
	}
	answer.Body.Close()
}

func TestANamedRouteReplacesThePrefixList(t *testing.T) {
	s := newStandin(t, false)
	var refuse atomic.Bool
	s.forward = func(w http.ResponseWriter, _ *http.Request, nonce string) {
		status := http.StatusCreated
		if refuse.Load() {
			status = http.StatusConflict
			w.Header().Set(HeaderCognateDirective, "refused")
		}
		w.Header().Set(HeaderSignature, s.key.Sign(ForwardResponsePayload(nonce, status)))
		w.WriteHeader(status)
	}
	client := s.client(t, func(cfg *Config) { *cfg = cfg.ForwardingRoutes("POST posts") })

	answer, err := client.ForwardRoute(context.Background(), browser("POST", "/posts", nil), visitor, "POST posts")
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()
	if answer.Status != http.StatusCreated {
		t.Errorf("answered %d", answer.Status)
	}
	if got := envelopeOf(t, s.seen()[0]); got != `{"context":{},"for":"203.0.113.9","host":"app.example.com","length":null,"proto":"https","route":"POST posts"}` {
		t.Errorf("envelope %s", got)
	}

	// PHP's router finds the route, among the listed ones.
	answer, err = client.ForwardRouter(context.Background(), browser("PATCH", "/posts", nil), visitor, "unmatched")
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()
	if got := envelopeOf(t, s.seen()[1]); got != `{"context":{},"fallback":"unmatched","for":"203.0.113.9","host":"app.example.com","length":null,"proto":"https"}` {
		t.Errorf("envelope %s", got)
	}

	// PHP's refusal of the route is no answer to the browser.
	refuse.Store(true)
	_, err = client.ForwardRoute(context.Background(), browser("POST", "/posts", nil), visitor, "POST posts")
	if _, invalid := errors.AsType[*InvalidResponseError](err); !invalid {
		t.Errorf("a refused route: %v", err)
	}

	// A route that isn't listed, and the path without a route, never leave the app.
	_, err = client.ForwardRoute(context.Background(), browser("GET", "/posts", nil), visitor, "GET|HEAD posts")
	if _, config := errors.AsType[*ConfigError](err); !config {
		t.Errorf("a route that isn't listed: %v", err)
	}
	if _, err = client.Forward(context.Background(), browser("POST", "/posts", nil), visitor); !isRefused(err, http.StatusNotFound) {
		t.Errorf("the path without a route: %v", err)
	}
	if sent := len(s.seen()); sent != 3 {
		t.Errorf("%d requests reached PHP", sent)
	}
}

func isRefused(err error, status int) bool {
	refused, ok := errors.AsType[*RefusedError](err)

	return ok && refused.Status == status
}

func TestForwardBodies(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) {
		cfg.Forward = []string{"/admin"}
		cfg.ForwardGuard.Raw = []string{"POST /admin/upload"}
	})
	ctx := context.Background()
	payload := bytes.Repeat([]byte("0123456789abcdef"), 5<<16)

	// A body with a length is streamed, with that length.
	request := browser("POST", "/admin/upload", bytes.NewReader(payload))
	request.Header.Set("Content-Type", "application/octet-stream")
	answer, err := client.Forward(ctx, request, visitor)
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()

	// A chunked body is read up to the limit and sent with a length.
	chunked := browser("POST", "/admin/upload", io.MultiReader(bytes.NewReader(payload[:1000]), bytes.NewReader(payload[1000:4000])))
	chunked.ContentLength, chunked.TransferEncoding = -1, []string{"chunked"}
	answer, err = client.Forward(ctx, chunked, visitor)
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()

	// No body: no length.
	empty := browser("POST", "/admin/empty", nil)
	empty.Header.Set("Content-Length", "0")
	answer, err = client.Forward(ctx, empty, visitor)
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()

	sent := s.seen()
	if !bytes.Equal(sent[0].Body, payload) || sent[0].Header.Get("Content-Length") != strconv.Itoa(len(payload)) {
		t.Errorf("streamed body: %d bytes, length %s", len(sent[0].Body), sent[0].Header.Get("Content-Length"))
	}
	if !strings.Contains(envelopeOf(t, sent[0]), `"length":`+strconv.Itoa(len(payload))) {
		t.Errorf("envelope %s", envelopeOf(t, sent[0]))
	}
	if !bytes.Equal(sent[1].Body, payload[:4000]) || sent[1].Header.Get("Content-Length") != "4000" || sent[1].Header.Get("Transfer-Encoding") != "" {
		t.Errorf("chunked body: %d bytes, length %q", len(sent[1].Body), sent[1].Header.Get("Content-Length"))
	}
	if !strings.Contains(envelopeOf(t, sent[1]), `"length":4000`) {
		t.Errorf("envelope %s", envelopeOf(t, sent[1]))
	}
	if !strings.Contains(envelopeOf(t, sent[2]), `"length":0`) || len(sent[2].Body) != 0 {
		t.Errorf("empty body: envelope %s", envelopeOf(t, sent[2]))
	}
}

func TestForwardStreamsAnswersPastTheCallLimit(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) {
		cfg.Forward = []string{"/admin"}
		cfg.MaxResponse = 1 << 20
	})
	block := bytes.Repeat([]byte("cognate-go-forward-"), 4096)
	const size = 20 << 20
	s.forward = func(w http.ResponseWriter, _ *http.Request, nonce string) {
		w.Header().Set("Content-Type", "application/octet-stream")
		s.signForward(w, nonce, http.StatusOK)
		for left := size; left > 0; {
			n, _ := w.Write(block[:min(len(block), left)])
			left -= n
		}
	}

	answer, err := client.Forward(context.Background(), browser("GET", "/admin/download", nil), visitor)
	if err != nil {
		t.Fatal(err)
	}
	defer answer.Body.Close()
	hash := sha256.New()
	n, err := io.Copy(hash, answer.Body)
	if err != nil || n != size {
		t.Fatalf("%d bytes, %v", n, err)
	}
	expected := sha256.New()
	for left := size; left > 0; {
		chunk := block[:min(len(block), left)]
		expected.Write(chunk)
		left -= len(chunk)
	}
	if hex.EncodeToString(hash.Sum(nil)) != hex.EncodeToString(expected.Sum(nil)) {
		t.Error("the answer's bytes differ")
	}
}

func TestUnsignedForwardAnswersAreRefused(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/admin"} })
	ctx := context.Background()

	s.unsigned.Store(true)
	if _, err := client.Forward(ctx, browser("GET", "/admin", nil), visitor); !isInvalid(err, "isn't signed") {
		t.Errorf("unsigned: %v", err)
	}
	s.unsigned.Store(false)

	// Signed for another status, or another nonce.
	s.forward = func(w http.ResponseWriter, _ *http.Request, nonce string) {
		w.Header().Set(HeaderSignature, s.key.Sign(ForwardResponsePayload(nonce, 200)))
		w.WriteHeader(http.StatusFound)
	}
	if _, err := client.Forward(ctx, browser("GET", "/admin", nil), visitor); !isInvalid(err, "isn't signed") {
		t.Errorf("another status: %v", err)
	}
	s.forward = func(w http.ResponseWriter, _ *http.Request, _ string) {
		s.signForward(w, "another-nonce-0000", http.StatusOK)
	}
	if _, err := client.Forward(ctx, browser("GET", "/admin", nil), visitor); !isInvalid(err, "isn't signed") {
		t.Errorf("another nonce: %v", err)
	}
}

func TestForwardContextsAndReplay(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/admin"} })
	tenant := &PhpContext{Name: "tenant", ID: "acme"}
	actAs, now, fakes := "web:1", "2026-12-05T10:00:00+00:00", "W10="

	ctx := InContext(context.Background(), tenant)
	answer, err := client.Forward(ctx, browser("GET", "/admin", nil), ClientInfo{IP: "127.0.0.1", Host: "127.0.0.1:8000"})
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()
	answer, err = client.Forward(WithReplay(ctx, &ForwardReplay{ActAs: &actAs, Now: &now, HTTPFakes: &fakes, Token: "replay-token"}), browser("GET", "/admin", nil), ClientInfo{IP: "127.0.0.1", Host: "127.0.0.1:8000"})
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()
	answer, err = client.Forward(WithReplay(context.Background(), &ForwardReplay{Token: "t"}), browser("GET", "/admin", nil), ClientInfo{IP: "::1", Host: "[::1]:8000"})
	if err != nil {
		t.Fatal(err)
	}
	answer.Body.Close()

	sent := s.seen()
	for i, want := range []string{
		`{"context":{"tenant":"acme"},"for":"127.0.0.1","host":"127.0.0.1:8000","length":null,"proto":"http"}`,
		`{"context":{"tenant":"acme"},"for":"127.0.0.1","host":"127.0.0.1:8000","length":null,"proto":"http","replay":{"act_as":"web:1","http_fakes":"W10=","now":"2026-12-05T10:00:00+00:00","token":"replay-token"}}`,
		`{"context":{},"for":"::1","host":"[::1]:8000","length":null,"proto":"http","replay":{"act_as":null,"now":null,"token":"t"}}`,
	} {
		if got := envelopeOf(t, sent[i]); got != want {
			t.Errorf("envelope %d: %s", i, got)
		}
	}
}

func TestForwardTimeoutCoversTheHeadersOnly(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) {
		cfg.Forward = []string{"/admin"}
		cfg.Timeout = 150 * time.Millisecond
	})
	ctx := context.Background()

	// One answer for both requests: the first one's handler still runs when the second is sent.
	s.forward = func(w http.ResponseWriter, r *http.Request, nonce string) {
		if strings.HasSuffix(r.URL.Path, "/slow") {
			time.Sleep(500 * time.Millisecond)
			s.signForward(w, nonce, http.StatusOK)

			return
		}
		s.signForward(w, nonce, http.StatusOK)
		for range 5 {
			w.Write([]byte("tick "))
			http.NewResponseController(w).Flush()
			time.Sleep(100 * time.Millisecond)
		}
	}
	_, err := client.Forward(ctx, browser("GET", "/admin/slow", nil), visitor)
	if timeout, ok := errors.AsType[*TimeoutError](err); !ok || timeout.Queued {
		t.Errorf("slow headers: %v", err)
	}

	// Headers in time, then a body slower than the timeout: it streams to the end.
	answer, err := client.Forward(ctx, browser("GET", "/admin/ticks", nil), visitor)
	if err != nil {
		t.Fatal(err)
	}
	body, err := io.ReadAll(answer.Body)
	answer.Body.Close()
	if err != nil || string(body) != strings.Repeat("tick ", 5) {
		t.Errorf("%q %v", body, err)
	}
}

func TestForwardConcurrencyHoldsUntilTheBodyIsClosed(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) {
		cfg.Forward = []string{"/admin"}
		cfg.ForwardMaxConcurrency = 1
		cfg.QueueTimeout = 50 * time.Millisecond
	})
	ctx := context.Background()

	first, err := client.Forward(ctx, browser("GET", "/admin", nil), visitor)
	if err != nil {
		t.Fatal(err)
	}
	_, err = client.Forward(ctx, browser("GET", "/admin", nil), visitor)
	if timeout, ok := errors.AsType[*TimeoutError](err); !ok || !timeout.Queued {
		t.Errorf("a second forward while the first streams: %v", err)
	}
	first.Body.Close()
	first.Body.Close()

	third, err := client.Forward(ctx, browser("GET", "/admin", nil), visitor)
	if err != nil {
		t.Fatalf("after the first closed: %v", err)
	}
	third.Body.Close()

	// Calls have slots of their own.
	if _, err := client.Call(ctx, "test", "echo", nil, nil); err != nil {
		t.Error(err)
	}
}

func TestTheTargetIsTheBrowsers(t *testing.T) {
	for raw, want := range map[string]string{
		"/admin/a%2Fb/?x=1%202&y": "/admin/a%2Fb/?x=1%202&y",
		"/admin?":                 "/admin?",
		"http://h/admin/x?y=1":    "/admin/x?y=1",
	} {
		request := browser("GET", "/", nil)
		request.RequestURI = raw
		if got, err := targetOf(request); err != nil || got != want {
			t.Errorf("%s: %q %v", raw, got, err)
		}
	}
	request := browser("OPTIONS", "/", nil)
	request.RequestURI = "*"
	if _, err := targetOf(request); !isRefused(err, 400) {
		t.Errorf("*: %v", err)
	}
}

// TestForwardDropsTheConnectorsHeaders: a forward to PHP never carries the connector's headers,
// and its signature still verifies there (the stand-in answers only a signed request).
func TestForwardDropsTheConnectorsHeaders(t *testing.T) {
	s := newStandin(t, false)
	client := s.client(t, func(cfg *Config) { cfg.Forward = []string{"/admin"} })
	connector := []string{"X-Cognate-Route", "X-Cognate-Nonce", "X-Cognate-Replayable", "X-Cognate-Directive", "X-Cognate-Directive-Signature", "X-Cognate-Served-By"}
	request := browser("GET", "/admin/users", nil)
	for _, name := range connector {
		request.Header.Set(name, "x")
	}
	answer, err := client.Forward(context.Background(), request, visitor)
	if err != nil {
		t.Fatal(err)
	}
	body, _ := io.ReadAll(answer.Body)
	answer.Body.Close()
	if answer.Status != 200 || string(body) != "forwarded" {
		t.Fatalf("%d %s", answer.Status, body)
	}
	for _, name := range connector {
		if s.seen()[0].Header.Get(name) != "" {
			t.Errorf("%s reached PHP", name)
		}
	}
}

// A connection that breaks once PHP has the forward: PHP may have run it, so it isn't sent again.
func TestAForwardPHPHasReadIsntSentAgain(t *testing.T) {
	var mu sync.Mutex
	var from []string
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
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
	}))
	defer server.Close()
	cfg := DefaultConfig(server.URL)
	cfg.Forward = []string{"/admin"}
	client, err := New(cfg, testAppKey)
	if err != nil {
		t.Fatal(err)
	}
	// The first answer isn't signed, which is an error too, but its connection is kept.
	for range 2 {
		if _, err := client.Forward(context.Background(), browser("GET", "/admin/users", nil), visitor); err == nil {
			t.Error("no error")
		}
	}
	mu.Lock()
	defer mu.Unlock()
	if len(from) != 2 || from[0] != from[1] {
		t.Errorf("PHP had requests from %v", from)
	}
}
