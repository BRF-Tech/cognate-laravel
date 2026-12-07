package bridge

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"io"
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
)

// testAppKey is a public test value made for these tests (32 bytes 0x20..0x3f), never a real
// key; otherKey is a second one.
const (
	testAppKey  = "base64:ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8="
	otherAppKey = "base64:QEFCQ0RFRkdISUpLTE1OT1BRUlNUVVZXWFlaW1xdXl8="
)

// seen is a request the stand-in received.
type seen struct {
	Endpoint string
	Method   string
	Target   string
	Header   http.Header
	Body     []byte
	Envelope string
}

// standin is a stand-in for the PHP side of the bridge: it checks every request's signature
// the way Cognate's VerifyBridgeRequest does and signs its answers, so the client is tested
// against the protocol without PHP. Tests change its answers through its fields.
type standin struct {
	t      testing.TB
	key    SigningKey
	server *httptest.Server
	url    string

	mu       sync.Mutex
	requests []seen

	active    atomic.Int32
	maxActive atomic.Int32
	conns     atomic.Int32

	// unsigned answers without a signature; forged signs with another key.
	unsigned atomic.Bool
	forged   atomic.Bool
	// call answers POST call; nil uses defaultCall.
	call func(w http.ResponseWriter, r *http.Request, body map[string]json.RawMessage, attempt int)
	// forward answers forwarded requests; nil answers 200 "forwarded".
	forward func(w http.ResponseWriter, r *http.Request, nonce string)
	// sessionWrite answers POST session/write; nil answers {"cookie": null}.
	sessionWrite func(w http.ResponseWriter, nonce string, body []byte)
	// sessionTouch answers POST session/touch; nil answers sessionTouchAnswer.
	sessionTouch func(w http.ResponseWriter, nonce string, body []byte)
	// sessionCookie is what health reports.
	sessionCookie string
	healthCalls   atomic.Int32
}

func newStandin(t testing.TB, unix bool) *standin {
	t.Helper()
	key, err := DeriveKey(testAppKey)
	if err != nil {
		t.Fatal(err)
	}
	s := &standin{t: t, key: key, sessionCookie: "php_session"}
	server := httptest.NewUnstartedServer(http.HandlerFunc(s.serve))
	server.Config.ConnState = func(_ net.Conn, state http.ConnState) {
		if state == http.StateNew {
			s.conns.Add(1)
		}
	}
	if unix {
		dir, err := os.MkdirTemp("", "cognate-go-br")
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { os.RemoveAll(dir) })
		path := filepath.Join(dir, "php.sock")
		listener, err := net.Listen("unix", path)
		if err != nil {
			t.Fatal(err)
		}
		server.Listener.Close()
		server.Listener = listener
		s.url = "unix://" + path
	}
	server.Start()
	t.Cleanup(server.Close)
	s.server = server
	if !unix {
		s.url = server.URL
	}

	return s
}

func (s *standin) client(t testing.TB, change func(cfg *Config)) *Client {
	t.Helper()
	cfg := DefaultConfig(s.url)
	cfg.Timeout = 5 * time.Second
	if change != nil {
		change(&cfg)
	}
	client, err := New(cfg, testAppKey)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(client.CloseIdleConnections)

	return client
}

func (s *standin) seen() []seen {
	s.mu.Lock()
	defer s.mu.Unlock()

	return append([]seen(nil), s.requests...)
}

func (s *standin) attempts(endpoint string) int {
	count := 0
	for _, request := range s.seen() {
		if request.Endpoint == endpoint {
			count++
		}
	}

	return count
}

// serve checks the signature, then answers like the PHP side.
func (s *standin) serve(w http.ResponseWriter, r *http.Request) {
	active := s.active.Add(1)
	defer s.active.Add(-1)
	for {
		current := s.maxActive.Load()
		if active <= current || s.maxActive.CompareAndSwap(current, active) {
			break
		}
	}

	endpoint, ok := strings.CutPrefix(r.URL.Path, "/_cognate-bridge/")
	if !ok {
		http.NotFound(w, r)

		return
	}
	timestamp, nonce, signature := r.Header.Get(HeaderTimestamp), r.Header.Get(HeaderNonce), r.Header.Get(HeaderSignature)
	if timestamp == "" || nonce == "" || signature == "" {
		s.answer(w, "", http.StatusNotFound, `{"ok":false,"error":{"code":"not_found","message":"Not Found."}}`)

		return
	}

	if strings.HasPrefix(endpoint, "forward/") || endpoint == "forward" {
		target := strings.TrimPrefix(r.RequestURI, "/_cognate-bridge/forward")
		envelope := r.Header.Get(HeaderForward)
		body, _ := io.ReadAll(r.Body)
		s.record(seen{Endpoint: "forward", Method: r.Method, Target: target, Header: r.Header.Clone(), Body: body, Envelope: envelope})
		if !s.key.Verify(ForwardPayload(r.Method, target, timestamp, nonce, envelope), signature) {
			s.answer(w, "", http.StatusUnauthorized, `{"ok":false,"error":{"code":"signature_invalid","message":"Invalid signature."}}`)

			return
		}
		if s.forward != nil {
			s.forward(w, r, nonce)

			return
		}
		s.signForward(w, nonce, http.StatusOK)
		w.Write([]byte("forwarded"))

		return
	}

	body, _ := io.ReadAll(r.Body)
	s.record(seen{Endpoint: endpoint, Method: r.Method, Target: r.RequestURI, Header: r.Header.Clone(), Body: body})
	if !s.key.Verify(RequestPayload(r.Method, endpoint, timestamp, nonce, body), signature) {
		s.answer(w, "", http.StatusUnauthorized, `{"ok":false,"error":{"code":"signature_invalid","message":"Invalid signature."}}`)

		return
	}

	switch endpoint {
	case "health":
		s.healthCalls.Add(1)
		s.ok(w, nonce, map[string]any{
			"protocol": Protocol, "package": "dev-main", "php": "8.4.0", "laravel": "13.0.0", "sapi": "cli-server",
			"schema_digest": "sha256:standin", "max_execution_time": 30, "session_cookie": s.sessionCookie,
		})
	case "schema":
		s.ok(w, nonce, map[string]any{"protocol": Protocol, "digest": "sha256:standin"})
	case "call":
		var decoded map[string]json.RawMessage
		if err := json.Unmarshal(body, &decoded); err != nil {
			s.answer(w, nonce, http.StatusBadRequest, `{"ok":false,"error":{"code":"bad_request","message":"The body is not a JSON object."}}`)

			return
		}
		call := s.call
		if call == nil {
			call = s.defaultCall
		}
		call(w, r, decoded, s.attempts("call"))
	case "auth/user":
		var decoded struct {
			Cookies map[string]string `json:"cookies"`
			Guard   string            `json:"guard"`
		}
		json.Unmarshal(body, &decoded)
		if decoded.Cookies[s.sessionCookie] == "good" {
			s.answer(w, nonce, http.StatusOK, `{"ok":true,"result":{"user":{"type":"user","id":7,"attributes":{"name":"Ada","email":"ada@example.test","age":36},"via":"session"}}}`)

			return
		}
		s.ok(w, nonce, map[string]any{"user": nil})
	case "context/resolve":
		var decoded map[string]string
		json.Unmarshal(body, &decoded)
		if decoded["context"] == "tenant" && decoded["by"] == "domain" && decoded["value"] == "acme.example.test" {
			s.answer(w, nonce, http.StatusOK, `{"ok":true,"result":{"context":{"name":"tenant","id":"acme","data":{"driver":"pgsql","schema":"tenant_acme"}}}}`)

			return
		}
		s.ok(w, nonce, map[string]any{"context": nil})
	case "session/write":
		if s.sessionWrite != nil {
			s.sessionWrite(w, nonce, body)

			return
		}
		s.ok(w, nonce, map[string]any{"cookie": nil})
	case "session/touch":
		if s.sessionTouch != nil {
			s.sessionTouch(w, nonce, body)

			return
		}
		s.answer(w, nonce, http.StatusOK, `{"ok":true,"result":`+sessionTouchAnswer+`}`)
	default:
		s.answer(w, nonce, http.StatusNotFound, `{"ok":false,"error":{"code":"not_found","message":"Not Found."}}`)
	}
}

// defaultCall answers the stand-in's services: test.echo returns its arguments, test.sleep
// waits args.ms, test.fail throws, test.unavailable is 503, test.big returns args.bytes bytes,
// test.flaky drops the connection on its first two attempts.
func (s *standin) defaultCall(w http.ResponseWriter, r *http.Request, body map[string]json.RawMessage, attempt int) {
	var service, method string
	json.Unmarshal(body["service"], &service)
	json.Unmarshal(body["method"], &method)
	var args map[string]json.RawMessage
	json.Unmarshal(body["args"], &args)
	requestNonce := r.Header.Get(HeaderNonce)

	switch service + "." + method {
	case "test.echo":
		s.answer(w, requestNonce, http.StatusOK, `{"ok":true,"result":`+string(body["args"])+`}`)
	case "test.sleep":
		var ms int
		json.Unmarshal(args["ms"], &ms)
		time.Sleep(time.Duration(ms) * time.Millisecond)
		s.answer(w, requestNonce, http.StatusOK, `{"ok":true,"result":"slept"}`)
	case "test.fail":
		s.answer(w, requestNonce, http.StatusInternalServerError, `{"ok":false,"error":{"code":"application_error","message":"The method threw an exception.","exception":"RuntimeException","trace_id":"t-1","details":null}}`)
	case "test.invalid":
		s.answer(w, requestNonce, http.StatusUnprocessableEntity, `{"ok":false,"error":{"code":"validation_failed","message":"The given data was invalid.","exception":null,"trace_id":null,"details":{"title":["The title field is required."]}}}`)
	case "test.unavailable":
		s.answer(w, requestNonce, http.StatusServiceUnavailable, `{"ok":false,"error":{"code":"unavailable","message":"Service Unavailable."}}`)
	case "test.big":
		var size int
		json.Unmarshal(args["bytes"], &size)
		s.answer(w, requestNonce, http.StatusOK, `{"ok":true,"result":"`+strings.Repeat("x", size)+`"}`)
	case "test.flaky":
		if attempt <= 2 {
			conn, _, err := http.NewResponseController(w).Hijack()
			if err == nil {
				conn.Close()
			}

			return
		}
		s.answer(w, requestNonce, http.StatusOK, `{"ok":true,"result":"third time"}`)
	default:
		s.answer(w, requestNonce, http.StatusNotFound, `{"ok":false,"error":{"code":"not_exposed","message":"Not exposed."}}`)
	}
}

func (s *standin) record(request seen) {
	s.mu.Lock()
	s.requests = append(s.requests, request)
	s.mu.Unlock()
}

func (s *standin) ok(w http.ResponseWriter, nonce string, result any) {
	encoded, err := json.Marshal(map[string]any{"ok": true, "result": result})
	if err != nil {
		s.t.Error(err)
	}
	s.answer(w, nonce, http.StatusOK, string(encoded))
}

// answer writes body with status, signed for nonce unless nonce is empty (an answer before
// verification) or the stand-in is set to answer unsigned or forged.
func (s *standin) answer(w http.ResponseWriter, nonce string, status int, body string) {
	w.Header().Set("Content-Type", "application/json")
	if nonce != "" && !s.unsigned.Load() {
		key := s.key
		if s.forged.Load() {
			key, _ = DeriveKey(otherAppKey)
		}
		w.Header().Set(HeaderSignature, key.Sign(ResponsePayload(nonce, status, []byte(body))))
	}
	w.WriteHeader(status)
	w.Write([]byte(body))
}

// signForward signs a forwarded request's answer, unless the stand-in answers unsigned.
func (s *standin) signForward(w http.ResponseWriter, nonce string, status int) {
	if !s.unsigned.Load() {
		w.Header().Set(HeaderSignature, s.key.Sign(ForwardResponsePayload(nonce, status)))
	}
	w.Header().Set("X-Cognate-Replay-Debug", "stripped")
	w.WriteHeader(status)
}

// envelopeOf decodes a recorded forward's envelope.
func envelopeOf(t testing.TB, request seen) string {
	t.Helper()
	decoded, err := base64.RawURLEncoding.DecodeString(request.Envelope)
	if err != nil {
		t.Fatalf("the envelope isn't base64url: %v", err)
	}

	return string(decoded)
}

func mustJSON(t testing.TB, value any) string {
	t.Helper()
	encoded, err := marshal(value)
	if err != nil {
		t.Fatal(err)
	}

	return string(bytes.TrimSpace(encoded))
}
