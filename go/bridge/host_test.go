package bridge

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"go.laravel.com/cache"
	"go.laravel.com/db"
	"go.laravel.com/redis"
)

// The host tests serve a stand-in package, textkit, through hand-written adapters shaped like
// the ones `cargo cognate bridge adapters --host go` writes, and sign requests the way the PHP
// and Rust callers do, with the laravel-go audience key.

var (
	errTooLong = errors.New("textkit: too long")
	errGone    = errors.New("textkit: gone")
	errBroken  = errors.New("textkit: broken")
)

type publicError struct{}

func (publicError) Error() string         { return "textkit: the printer is out of paper (internal detail)" }
func (publicError) PublicMessage() string { return "The printer is out of paper." }

type appMarker struct{}

// hostTest is a host over the stand-in package, with what its methods saw.
type hostTest struct {
	host    *Host
	key     SigningKey
	log     *bytes.Buffer
	runs    atomic.Int32
	counted atomic.Int32
	release chan struct{}
	php     *standin
}

func textkitMethods(ht *hostTest) []Method {
	return []Method{
		{Name: "shout", ActingAs: "none", Context: "none", DB: "none", Run: func(ctx context.Context, c *Call) (any, error) {
			text := Arg[string](c, "text")
			times := ArgOr[int64](c, "times", 1)
			if err := c.Done(); err != nil {
				return nil, err
			}
			ht.runs.Add(1)

			return strings.Repeat(strings.ToUpper(text), int(times)), nil
		}},
		{Name: "types", ActingAs: "none", Context: "none", DB: "none", Run: func(ctx context.Context, c *Call) (any, error) {
			out := map[string]any{
				"ratio": Arg[float64](c, "ratio"),
				"flag":  Arg[bool](c, "flag"),
				"maybe": Arg[*int64](c, "maybe"),
				"tags":  Arg[[]string](c, "tags"),
				"sizes": Arg[map[string]int64](c, "sizes"),
			}
			if err := c.Done(); err != nil {
				return nil, err
			}

			return out, nil
		}},
		{Name: "check", ActingAs: "none", Context: "none", DB: "none", Errors: []DeclaredError{
			{Err: errTooLong, Code: "validation_failed", Status: 422, Message: "The text is too long.", Field: "text"},
			{Err: errGone, Code: "http_error", Status: 410, Message: "Gone for good."},
			{Err: errBroken, Code: "application_error", Status: 500, Message: "The kit is broken.", Exception: `App\Exceptions\KitBroken`},
		}, Run: func(ctx context.Context, c *Call) (any, error) {
			kind := Arg[string](c, "kind")
			if err := c.Done(); err != nil {
				return nil, err
			}
			switch kind {
			case "too_long":
				return nil, fmt.Errorf("checking: %w", errTooLong)
			case "gone":
				return nil, errGone
			case "broken":
				return nil, errBroken
			case "validation":
				return nil, &ValidationError{Errors: map[string][]string{"text": {"Too short."}}}
			case "http":
				return nil, &HTTPError{Status: 409, Message: "Already printed."}
			case "forbidden":
				return nil, ErrForbidden
			case "missing":
				return nil, ErrModelNotFound
			case "guest":
				return nil, ErrUnauthenticated
			case "public":
				return nil, publicError{}
			}

			return nil, errors.New("textkit: secret internal detail")
		}},
		{Name: "boom", ActingAs: "none", Context: "none", DB: "none", Run: func(ctx context.Context, c *Call) (any, error) {
			panic("textkit: index out of range (internal detail)")
		}},
		{Name: "dbtouch", ActingAs: "none", Context: "none", DB: "none", Run: func(ctx context.Context, c *Call) (any, error) {
			_ = db.From(ctx)

			return "unreachable", nil
		}},
		{Name: "dbwrite", ActingAs: "none", Context: "none", DB: "write", Run: func(ctx context.Context, c *Call) (any, error) {
			return ctx.Value(appMarker{}), nil
		}},
		{Name: "slow", ActingAs: "none", Context: "none", DB: "none", Timeout: 200 * time.Millisecond, Run: func(ctx context.Context, c *Call) (any, error) {
			ht.runs.Add(1)
			select {
			case <-ctx.Done():
				return nil, ctx.Err()
			case <-time.After(5 * time.Second):
				return "late", nil
			}
		}},
		{Name: "stubborn", ActingAs: "none", Context: "none", DB: "none", Timeout: 100 * time.Millisecond, Run: func(ctx context.Context, c *Call) (any, error) {
			time.Sleep(600 * time.Millisecond)

			return "late", nil
		}},
		{Name: "hold", ActingAs: "none", Context: "none", DB: "none", Run: func(ctx context.Context, c *Call) (any, error) {
			<-ht.release

			return "released", nil
		}},
		{Name: "file", ActingAs: "none", Context: "none", DB: "none", Download: true, Run: func(ctx context.Context, c *Call) (any, error) {
			return Download{Name: "a.txt", Type: "text/plain", Bytes: []byte("hello")}, nil
		}},
		{Name: "whoami", ActingAs: "required", Context: "tenant", DB: "none", Run: func(ctx context.Context, c *Call) (any, error) {
			out := map[string]any{
				"user":   c.UserID(),
				"name":   c.UserAttribute("name"),
				"tenant": c.TenantID(),
				"guard":  UserFrom(ctx).Guard,
				"data":   TenantFrom(ctx).Data,
				"chain":  ChainFrom(ctx),
			}
			if err := c.Done(); err != nil {
				return nil, err
			}

			return out, nil
		}},
		{Name: "nobody", ActingAs: "optional", Context: "none", DB: "none", Run: func(ctx context.Context, c *Call) (any, error) {
			return map[string]any{"user": UserFrom(ctx) != nil, "tenant": TenantFrom(ctx) != nil}, nil
		}},
		{Name: "count", Idempotent: true, ActingAs: "optional", Context: "none", DB: "none", Run: func(ctx context.Context, c *Call) (any, error) {
			_ = ArgOr[string](c, "note", "")
			if err := c.Done(); err != nil {
				return nil, err
			}

			return ht.counted.Add(1), nil
		}},
		{Name: "nested", ActingAs: "none", Context: "none", DB: "none", Run: func(ctx context.Context, c *Call) (any, error) {
			client, err := New(DefaultConfig(ht.php.url), testAppKey)
			if err != nil {
				return nil, err
			}
			defer client.CloseIdleConnections()
			_, err = client.Call(ctx, "test", "echo", nil, nil)
			if loop, ok := errors.AsType[*LoopError](err); ok {
				return nil, &HTTPError{Status: loop.StatusCode(), Message: loop.Error()}
			}

			return "called", err
		}},
	}
}

// testSchema is the schema of services, with its digest: what the generator writes.
func testSchema(t testing.TB, services []Service) []byte {
	t.Helper()
	described := map[string]any{}
	for _, service := range services {
		methods := map[string]any{}
		for _, method := range service.Methods {
			methods[method.Name] = map[string]any{"description": "A test method.", "idempotent": method.Idempotent}
		}
		described[service.Name] = map[string]any{"methods": methods}
	}
	schema := map[string]any{"protocol": Protocol, "host": "go", "services": described, "$defs": map[string]any{}}
	raw, err := marshal(schema)
	if err != nil {
		t.Fatal(err)
	}
	digest, err := SchemaDigest(raw)
	if err != nil {
		t.Fatal(err)
	}
	schema["digest"] = digest
	raw, _ = marshal(schema)

	return raw
}

func newHostTest(t testing.TB, change func(cfg *HostConfig)) *hostTest {
	t.Helper()
	ht := &hostTest{log: &bytes.Buffer{}, release: make(chan struct{}), php: newStandin(t, false)}
	services := []Service{{Name: "textkit", Methods: textkitMethods(ht)}}
	cfg := HostConfig{
		Store:      SharedStore(cache.NewMemoryStore()),
		AppContext: func(ctx context.Context) context.Context { return context.WithValue(ctx, appMarker{}, "the app") },
		Logger:     slog.New(slog.NewTextHandler(&lockedWriter{w: ht.log}, nil)),
	}
	if change != nil {
		change(&cfg)
	}
	host, err := NewHost(cfg, testAppKey, &Adapters{Schema: testSchema(t, services), Services: services})
	if err != nil {
		t.Fatal(err)
	}
	ht.host = host
	ht.key, _ = PeerKey(testAppKey, AudienceGo)

	return ht
}

type lockedWriter struct {
	mu sync.Mutex
	w  io.Writer
}

func (l *lockedWriter) Write(p []byte) (int, error) {
	l.mu.Lock()
	defer l.mu.Unlock()

	return l.w.Write(p)
}

// request is a request to the host, signed with key unless unsigned.
type request struct {
	method, endpoint string
	body             string
	key              *SigningKey
	nonce, timestamp string
	header           http.Header
	remote           string
	unsigned         bool
}

// answer is the host's answer, with its signature checked against the request's nonce.
type hostAnswer struct {
	status int
	header http.Header
	body   []byte
	signed bool
	result json.RawMessage
	error  map[string]any
}

func (ht *hostTest) send(t testing.TB, req request) hostAnswer {
	t.Helper()
	if req.method == "" {
		req.method = http.MethodPost
	}
	if req.endpoint == "" {
		req.endpoint = "call"
	}
	key := ht.key
	if req.key != nil {
		key = *req.key
	}
	if req.nonce == "" {
		req.nonce = NewNonce()
	}
	if req.timestamp == "" {
		req.timestamp = strconv.FormatInt(time.Now().Unix(), 10)
	}
	r := httptest.NewRequest(req.method, "/_cognate-bridge/"+req.endpoint, strings.NewReader(req.body))
	r.RemoteAddr = "127.0.0.1:40000"
	if req.remote != "" {
		r.RemoteAddr = req.remote
	}
	if req.body != "" {
		r.Header.Set("Content-Type", "application/json")
	}
	if !req.unsigned {
		r.Header.Set(HeaderTimestamp, req.timestamp)
		r.Header.Set(HeaderNonce, req.nonce)
		r.Header.Set(HeaderSignature, key.Sign(RequestPayload(req.method, req.endpoint, req.timestamp, req.nonce, []byte(req.body))))
	}
	for name, values := range req.header {
		r.Header[name] = values
	}
	w := httptest.NewRecorder()
	ht.host.ServeHTTP(w, r)

	answer := hostAnswer{status: w.Code, header: w.Header(), body: w.Body.Bytes()}
	if signature := w.Header().Get(HeaderSignature); signature != "" {
		payload := ResponsePayload(req.nonce, w.Code, answer.body)
		if meta := w.Header().Get(HeaderDownload); meta != "" {
			payload = DownloadPayload(req.nonce, w.Code, meta, SHA256Hex(answer.body))
		}
		if !ht.key.Verify(payload, signature) {
			t.Fatalf("the %d answer's signature doesn't verify", w.Code)
		}
		answer.signed = true
	}
	var envelope struct {
		OK     bool            `json:"ok"`
		Result json.RawMessage `json:"result"`
		Error  map[string]any  `json:"error"`
	}
	if json.Unmarshal(answer.body, &envelope) == nil {
		answer.result, answer.error = envelope.Result, envelope.Error
	}

	return answer
}

func call(service, method string, args string, extra string) string {
	if args == "" {
		args = "{}"
	}
	body := `{"service":"` + service + `","method":"` + method + `","args":` + args
	if extra != "" {
		body += "," + extra
	}

	return body + "}"
}

func (a hostAnswer) code() string {
	code, _ := a.error["code"].(string)

	return code
}

func TestHostRefusesToStartWithoutASharedStore(t *testing.T) {
	services := []Service{{Name: "textkit", Methods: []Method{{Name: "shout", ActingAs: "none", Context: "none", DB: "none", Run: func(context.Context, *Call) (any, error) { return nil, nil }}}}}
	adapters := &Adapters{Schema: testSchema(t, services), Services: services}
	type ownStore struct{ cache.Store }

	for name, store := range map[string]cache.Store{
		"no store":       nil,
		"memory":         cache.NewMemoryStore(),
		"discard":        &cache.DiscardStore{},
		"failover":       cache.NewFailoverStore(cache.NewMemoryStore()),
		"an unknown one": ownStore{cache.NewMemoryStore()},
	} {
		if _, err := NewHost(HostConfig{Store: store}, testAppKey, adapters); err == nil {
			t.Errorf("%s: the host started", name)
		} else if _, ok := errors.AsType[*ConfigError](err); !ok {
			t.Errorf("%s: %T %v", name, err, err)
		}
	}
	for name, store := range map[string]cache.Store{
		"database":           &cache.DatabaseStore{},
		"redis":              &redis.CacheStore{},
		"declared as shared": SharedStore(cache.NewMemoryStore()),
	} {
		if _, err := NewHost(HostConfig{Store: store}, testAppKey, adapters); err != nil {
			t.Errorf("%s: %v", name, err)
		}
	}
}

func TestHostRefusesABadRegistry(t *testing.T) {
	run := func(context.Context, *Call) (any, error) { return nil, nil }
	plain := []Service{{Name: "textkit", Methods: []Method{{Name: "shout", ActingAs: "none", Context: "none", DB: "none", Run: run}}}}
	store := SharedStore(cache.NewMemoryStore())
	start := func(cfg HostConfig, adapters *Adapters) error {
		cfg.Store = store
		_, err := NewHost(cfg, testAppKey, adapters)

		return err
	}

	edited := bytes.Replace(testSchema(t, plain), []byte(`"idempotent":false`), []byte(`"idempotent":true`), 1)
	other := []Service{{Name: "textkit", Methods: []Method{{Name: "other", ActingAs: "none", Context: "none", DB: "none", Run: run}}}}
	writes := []Service{{Name: "textkit", Methods: []Method{{Name: "shout", ActingAs: "none", Context: "none", DB: "write", Run: run}}}}
	for name, err := range map[string]error{
		"an edited schema":           start(HostConfig{}, &Adapters{Schema: edited, Services: plain}),
		"a method the schema lacks":  start(HostConfig{}, &Adapters{Schema: testSchema(t, plain), Services: other}),
		"no adapters":                start(HostConfig{}, nil),
		"a database without the app": start(HostConfig{}, &Adapters{Schema: testSchema(t, writes), Services: writes}),
		"no Run":                     start(HostConfig{}, &Adapters{Schema: testSchema(t, plain), Services: []Service{{Name: "textkit", Methods: []Method{{Name: "shout", ActingAs: "none", Context: "none", DB: "none"}}}}}),
		"an unknown db":              start(HostConfig{}, &Adapters{Schema: testSchema(t, plain), Services: []Service{{Name: "textkit", Methods: []Method{{Name: "shout", ActingAs: "none", Context: "none", DB: "all", Run: run}}}}}),
		"a bad name":                 start(HostConfig{Name: "Go Host"}, &Adapters{Schema: testSchema(t, plain), Services: plain}),
		"a bad audience":             start(HostConfig{Audience: "laravel go"}, &Adapters{Schema: testSchema(t, plain), Services: plain}),
		"a bad allow entry":          start(HostConfig{Allow: []string{"everyone"}}, &Adapters{Schema: testSchema(t, plain), Services: plain}),
		"a schema for another proto": start(HostConfig{}, &Adapters{Schema: []byte(`{"protocol":"other"}`), Services: plain}),
	} {
		if err == nil {
			t.Errorf("%s: the host started", name)
		}
	}
	if err := start(HostConfig{AppContext: func(ctx context.Context) context.Context { return ctx }}, &Adapters{Schema: testSchema(t, writes), Services: writes}); err != nil {
		t.Errorf("a database with the app: %v", err)
	}
}

func TestHostHealthAndSchemaAreSigned(t *testing.T) {
	ht := newHostTest(t, nil)

	health := ht.send(t, request{method: http.MethodGet, endpoint: "health"})
	var fields map[string]any
	if err := json.Unmarshal(health.result, &fields); err != nil || health.status != 200 || !health.signed {
		t.Fatalf("health: %d %s", health.status, health.body)
	}
	if fields["protocol"] != Protocol || fields["host"] != "go" || fields["audience"] != AudienceGo || fields["schema_digest"] != ht.host.SchemaDigest() || fields["max_timeout_ms"] != float64(60000) {
		t.Errorf("health %v", fields)
	}

	schema := ht.send(t, request{method: http.MethodGet, endpoint: "schema"})
	digest, err := SchemaDigest(schema.result)
	if err != nil || digest != ht.host.SchemaDigest() || !schema.signed {
		t.Errorf("schema: %v %s", err, schema.body)
	}
}

func TestHostCallsRunTheAdapter(t *testing.T) {
	ht := newHostTest(t, nil)

	answer := ht.send(t, request{body: call("textkit", "shout", `{"text":"hi","times":2}`, "")})
	if answer.status != 200 || !answer.signed || string(answer.result) != `"HIHI"` {
		t.Errorf("shout: %d %s", answer.status, answer.body)
	}
	answer = ht.send(t, request{body: call("textkit", "shout", `{"text":"hi"}`, "")})
	if string(answer.result) != `"HI"` {
		t.Errorf("a default: %s", answer.body)
	}
	answer = ht.send(t, request{body: call("textkit", "types", `{"ratio":1.5,"flag":true,"maybe":null,"tags":["a","b"],"sizes":{"x":1}}`, "")})
	if answer.status != 200 || string(answer.result) != `{"flag":true,"maybe":null,"ratio":1.5,"sizes":{"x":1},"tags":["a","b"]}` {
		t.Errorf("types: %d %s", answer.status, answer.body)
	}
	answer = ht.send(t, request{body: call("textkit", "types", `{"ratio":2,"flag":false,"maybe":7,"tags":[],"sizes":{}}`, "")})
	if answer.status != 200 || string(answer.result) != `{"flag":false,"maybe":7,"ratio":2,"sizes":{},"tags":[]}` {
		t.Errorf("types again: %d %s", answer.status, answer.body)
	}
}

func TestHostArgumentsAreStrict(t *testing.T) {
	ht := newHostTest(t, nil)
	for args, message := range map[string]string{
		`{"text":"hi","extra":1}`:                    "args.extra: unknown argument.",
		`{}`:                                         "args.text: missing.",
		`{"text":7}`:                                 "args.text: expected a string.",
		`{"text":"hi","times":"2"}`:                  "args.times: expected an integer.",
		`{"text":"hi","times":2.0}`:                  "args.times: expected an integer.",
		`{"text":"hi","times":1e2}`:                  "args.times: expected an integer.",
		`{"text":"hi","times":null}`:                 "args.times: expected an integer.",
		`{"text":"hi","times":99999999999999999999}`: "args.times: expected an integer within 64 bits.",
		`[]`: "`args` must be an object of named arguments.",
	} {
		answer := ht.send(t, request{body: call("textkit", "shout", args, "")})
		if answer.status != 422 || answer.code() != "invalid_arguments" || answer.error["message"] != message || !answer.signed {
			t.Errorf("%s: %d %s", args, answer.status, answer.body)
		}
	}
	for args, message := range map[string]string{
		`{"ratio":"1","flag":true,"maybe":null,"tags":[],"sizes":{}}`:      "args.ratio: expected a number.",
		`{"ratio":1,"flag":1,"maybe":null,"tags":[],"sizes":{}}`:           "args.flag: expected a boolean.",
		`{"ratio":1,"flag":true,"maybe":"x","tags":[],"sizes":{}}`:         "args.maybe: expected an integer or null.",
		`{"ratio":1,"flag":true,"maybe":null,"tags":[1],"sizes":{}}`:       "args.tags: item 0: expected a string.",
		`{"ratio":1,"flag":true,"maybe":null,"tags":null,"sizes":{}}`:      "args.tags: expected a list.",
		`{"ratio":1,"flag":true,"maybe":null,"tags":[],"sizes":{"x":"1"}}`: "args.sizes: x: expected an integer.",
	} {
		answer := ht.send(t, request{body: call("textkit", "types", args, "")})
		if answer.status != 422 || answer.error["message"] != message {
			t.Errorf("%s: %d %s", args, answer.status, answer.body)
		}
	}
	if ht.runs.Load() != 0 {
		t.Errorf("the package ran %d times on refused arguments", ht.runs.Load())
	}
}

func TestHostRefusesWhatTheBridgeRefuses(t *testing.T) {
	ht := newHostTest(t, func(cfg *HostConfig) { cfg.Allow = []string{"loopback", "10.1.0.0/16"} })
	shout := call("textkit", "shout", `{"text":"hi"}`, "")
	rust, _ := PeerKey(testAppKey, AudienceRust)
	php, _ := DeriveKey(testAppKey)
	other, _ := PeerKey(otherAppKey, AudienceGo)
	old := time.Now().Add(-time.Minute).Unix()

	for name, c := range map[string]struct {
		req    request
		status int
		code   string
	}{
		"unsigned":                 {request{body: shout, unsigned: true}, 404, "not_found"},
		"an unknown endpoint":      {request{endpoint: "auth/user", body: "{}"}, 404, "not_found"},
		"GET call":                 {request{method: http.MethodGet, body: ""}, 405, "method_not_allowed"},
		"a forwarding header":      {request{body: shout, header: http.Header{"X-Forwarded-For": {"127.0.0.1"}}}, 403, "transport_not_allowed"},
		"X-Real-IP":                {request{body: shout, header: http.Header{"X-Real-Ip": {"127.0.0.1"}}}, 403, "transport_not_allowed"},
		"a public address":         {request{body: shout, remote: "203.0.113.9:4000"}, 403, "transport_not_allowed"},
		"a Unix peer, not allowed": {request{body: shout, remote: "@"}, 403, "transport_not_allowed"},
		"a malformed signature":    {request{body: shout, header: http.Header{"X-Cognate-Bridge-Signature": {"xyz"}}}, 401, "signature_invalid"},
		"an expired signature":     {request{body: shout, timestamp: strconv.FormatInt(old, 10)}, 401, "signature_expired"},
		"the Rust audience's key":  {request{body: shout, key: &rust}, 401, "signature_invalid"},
		"the PHP bridge's key":     {request{body: shout, key: &php}, 401, "signature_invalid"},
		"another APP_KEY":          {request{body: shout, key: &other}, 401, "signature_invalid"},
		"a body too large":         {request{body: call("textkit", "shout", `{"text":"`+strings.Repeat("a", 1<<20)+`"}`, "")}, 413, "body_too_large"},
		"not JSON":                 {request{body: "{"}, 400, "bad_request"},
		"an unknown key":           {request{body: call("textkit", "shout", `{"text":"hi"}`, `"code":"x"`)}, 400, "bad_request"},
		"PHP contexts":             {request{body: call("textkit", "shout", `{"text":"hi"}`, `"context":{"tenant":"acme"}`)}, 422, "invalid_context"},
		"an unknown method":        {request{body: call("textkit", "purge", "", "")}, 404, "not_exposed"},
		"an unknown service":       {request{body: call("other", "shout", "", "")}, 404, "not_exposed"},
		"another schema":           {request{body: shout, header: http.Header{"X-Cognate-Bridge-Schema": {"sha256:0"}}}, 409, "schema_mismatch"},
		"a multipart call":         {request{body: shout, header: http.Header{"Content-Type": {"multipart/form-data; boundary=x"}}}, 422, "invalid_arguments"},
	} {
		answer := ht.send(t, c.req)
		if answer.status != c.status || answer.code() != c.code {
			t.Errorf("%s: %d %s", name, answer.status, answer.body)
		}
		if signed := c.status == 409 || c.status == 400 || c.status == 422 || c.code == "not_exposed"; answer.signed != signed {
			t.Errorf("%s: signed %v", name, answer.signed)
		}
	}
	if ht.runs.Load() != 0 {
		t.Errorf("the package ran %d times on refused requests", ht.runs.Load())
	}

	if answer := ht.send(t, request{body: shout, remote: "10.1.2.3:4000"}); answer.status != 200 {
		t.Errorf("an allowed CIDR: %d %s", answer.status, answer.body)
	}
	unix := newHostTest(t, nil)
	if answer := unix.send(t, request{body: shout, remote: "@"}); answer.status != 200 {
		t.Errorf("a Unix peer: %d %s", answer.status, answer.body)
	}

	nonce := NewNonce()
	if answer := ht.send(t, request{body: shout, nonce: nonce}); answer.status != 200 {
		t.Fatalf("first: %d %s", answer.status, answer.body)
	}
	if answer := ht.send(t, request{body: shout, nonce: nonce}); answer.status != 401 || answer.code() != "nonce_reused" || answer.signed {
		t.Errorf("a replay: %d %s", answer.status, answer.body)
	}
}

func TestHostVerifiesPreviousKeys(t *testing.T) {
	ht := newHostTest(t, func(cfg *HostConfig) { cfg.PreviousKeys = []string{otherAppKey} })
	previous, _ := PeerKey(otherAppKey, AudienceGo)
	r := httptest.NewRequest(http.MethodPost, "/_cognate-bridge/call", strings.NewReader(call("textkit", "shout", `{"text":"a"}`, "")))
	r.RemoteAddr = "127.0.0.1:1"
	timestamp, nonce := strconv.FormatInt(time.Now().Unix(), 10), NewNonce()
	body, _ := io.ReadAll(r.Body)
	r.Body = io.NopCloser(bytes.NewReader(body))
	r.Header.Set(HeaderTimestamp, timestamp)
	r.Header.Set(HeaderNonce, nonce)
	r.Header.Set(HeaderSignature, previous.Sign(RequestPayload("POST", "call", timestamp, nonce, body)))
	w := httptest.NewRecorder()
	ht.host.ServeHTTP(w, r)
	if w.Code != 200 || !previous.Verify(ResponsePayload(nonce, 200, w.Body.Bytes()), w.Header().Get(HeaderSignature)) {
		t.Errorf("a previous key: %d %s", w.Code, w.Body.String())
	}
}

func TestHostErrorsCrossAsWhatTheyMean(t *testing.T) {
	ht := newHostTest(t, nil)
	validation := []any{`Illuminate\Validation\ValidationException`, "Exception", "Stringable", "Throwable"}
	httpChain := []any{`Symfony\Component\HttpKernel\Exception\HttpException`, "RuntimeException", "Exception", "Stringable", `Symfony\Component\HttpKernel\Exception\HttpExceptionInterface`, "Throwable"}

	for kind, want := range map[string]struct {
		status  int
		code    string
		message string
		chain   []any
		details string
	}{
		"too_long":   {422, "validation_failed", "The text is too long.", validation, `{"errors":{"text":["The text is too long."]}}`},
		"gone":       {410, "http_error", "Gone for good.", httpChain, "null"},
		"broken":     {500, "application_error", "The kit is broken.", []any{`App\Exceptions\KitBroken`}, "null"},
		"validation": {422, "validation_failed", "The call rejected its input.", validation, `{"errors":{"text":["Too short."]}}`},
		"http":       {409, "http_error", "Already printed.", httpChain, "null"},
		"forbidden":  {403, "forbidden", "The call refused the action.", []any{`Illuminate\Auth\Access\AuthorizationException`, "Exception", "Stringable", "Throwable"}, "null"},
		"missing":    {404, "model_not_found", "A model the call looked up does not exist.", []any{`Illuminate\Database\Eloquent\ModelNotFoundException`, `Illuminate\Database\RecordsNotFoundException`, "RuntimeException", "Exception", "Stringable", "Throwable"}, "null"},
		"guest":      {401, "unauthenticated", "The call needs a user.", []any{`Illuminate\Auth\AuthenticationException`, "Exception", "Stringable", "Throwable"}, "null"},
		"public":     {500, "application_error", "The printer is out of paper.", []any{}, "null"},
		"anything":   {500, "application_error", "The package call failed; see the host's log for this trace_id.", []any{}, "null"},
	} {
		answer := ht.send(t, request{body: call("textkit", "check", `{"kind":"`+kind+`"}`, "")})
		details, _ := json.Marshal(answer.error["details"])
		chain, _ := answer.error["exception_chain"].([]any)
		if answer.status != want.status || answer.code() != want.code || answer.error["message"] != want.message || !answer.signed || string(details) != want.details || fmt.Sprint(chain) != fmt.Sprint(want.chain) {
			t.Errorf("%s: %d %s", kind, answer.status, answer.body)
		}
		if len(want.chain) > 0 && answer.error["exception"] != want.chain[0] || len(want.chain) == 0 && answer.error["exception"] != nil {
			t.Errorf("%s: exception %v", kind, answer.error["exception"])
		}
		traced := answer.error["trace_id"] != nil
		if traced != (want.code == "application_error") {
			t.Errorf("%s: trace_id %v", kind, answer.error["trace_id"])
		}
		if strings.Contains(string(answer.body), "internal detail") {
			t.Errorf("%s: the answer leaks the package's own message: %s", kind, answer.body)
		}
	}
	if log := ht.log.String(); !strings.Contains(log, "textkit: secret internal detail") || !strings.Contains(log, "textkit: the printer is out of paper (internal detail)") {
		t.Errorf("the host's log has: %s", log)
	}
}

func TestHostPanicsBecomeSignedFailures(t *testing.T) {
	ht := newHostTest(t, nil)
	for _, method := range []string{"boom", "dbtouch"} {
		answer := ht.send(t, request{body: call("textkit", method, "", "")})
		if answer.status != 500 || answer.code() != "application_error" || !answer.signed || answer.error["trace_id"] == nil || strings.Contains(string(answer.body), "internal detail") || strings.Contains(string(answer.body), "needs the application") {
			t.Errorf("%s: %d %s", method, answer.status, answer.body)
		}
		if !strings.Contains(ht.log.String(), answer.error["trace_id"].(string)) {
			t.Errorf("%s: the log doesn't name the trace_id", method)
		}
	}
	log := ht.log.String()
	if !strings.Contains(log, "index out of range (internal detail)") || !strings.Contains(log, "goroutine") || !strings.Contains(log, "needs the application") {
		t.Errorf("the host's log: %s", log)
	}
	if answer := ht.send(t, request{body: call("textkit", "dbwrite", "", "")}); string(answer.result) != `"the app"` {
		t.Errorf("a method that writes gets the app: %s", answer.body)
	}
}

func TestHostDeadlines(t *testing.T) {
	ht := newHostTest(t, nil)

	past := time.Now().Add(-time.Second).UnixMilli()
	answer := ht.send(t, request{body: call("textkit", "slow", "", fmt.Sprintf(`"scope":{"deadline":%d,"chain":["php"]}`, past))})
	if answer.status != 504 || answer.code() != "deadline_exceeded" || !answer.signed || ht.runs.Load() != 0 {
		t.Errorf("a passed deadline: %d %s (runs %d)", answer.status, answer.body, ht.runs.Load())
	}

	start := time.Now()
	answer = ht.send(t, request{body: call("textkit", "slow", "", "")})
	if took := time.Since(start); answer.status != 504 || answer.code() != "deadline_exceeded" || took < 150*time.Millisecond || took > 2*time.Second {
		t.Errorf("the method's own timeout: %d %s after %s", answer.status, answer.body, took)
	}

	start = time.Now()
	soon := time.Now().Add(80 * time.Millisecond).UnixMilli()
	answer = ht.send(t, request{body: call("textkit", "slow", "", fmt.Sprintf(`"scope":{"deadline":%d}`, soon))})
	if took := time.Since(start); answer.status != 504 || took > 400*time.Millisecond {
		t.Errorf("the caller's deadline first: %d after %s", answer.status, took)
	}

	start = time.Now()
	answer = ht.send(t, request{body: call("textkit", "stubborn", "", "")})
	if took := time.Since(start); answer.status != 504 || took > 500*time.Millisecond {
		t.Errorf("a package that ignores its context: %d after %s", answer.status, took)
	}

	for _, scope := range []string{`"scope":{"deadline":"soon"}`, `"scope":{"chain":["PHP"]}`, `"scope":{"chain":"php"}`, `"scope":{"later":1}`, `"scope":[]`} {
		if answer := ht.send(t, request{body: call("textkit", "shout", `{"text":"a"}`, scope)}); answer.status != 400 || answer.code() != "bad_request" {
			t.Errorf("%s: %d %s", scope, answer.status, answer.body)
		}
	}
}

func TestHostRefusesLoops(t *testing.T) {
	ht := newHostTest(t, nil)

	for _, chain := range []string{`["go"]`, `["php","go"]`, `["rust","go","php"]`} {
		answer := ht.send(t, request{body: call("textkit", "shout", `{"text":"a"}`, `"scope":{"chain":`+chain+`}`)})
		if answer.status != 508 || answer.code() != "peer_loop" || !answer.signed {
			t.Errorf("%s: %d %s", chain, answer.status, answer.body)
		}
	}
	if ht.runs.Load() != 0 {
		t.Error("a loop ran the package")
	}

	// A call from inside a host call carries the chain on, and refuses to call PHP when PHP is
	// already waiting on it.
	answer := ht.send(t, request{body: call("textkit", "nested", "", `"scope":{"chain":["rust"]}`)})
	if answer.status != 200 || string(answer.result) != `"called"` {
		t.Fatalf("nested from rust: %d %s", answer.status, answer.body)
	}
	seen := ht.php.seen()
	var sent struct {
		Scope struct {
			Deadline int64    `json:"deadline"`
			Chain    []string `json:"chain"`
		} `json:"scope"`
	}
	if err := json.Unmarshal(seen[len(seen)-1].Body, &sent); err != nil || fmt.Sprint(sent.Scope.Chain) != "[rust go]" || sent.Scope.Deadline < time.Now().UnixMilli() {
		t.Errorf("the nested call's scope: %s", seen[len(seen)-1].Body)
	}
	before := len(ht.php.seen())
	answer = ht.send(t, request{body: call("textkit", "nested", "", `"scope":{"chain":["php"]}`)})
	if answer.status != 508 || len(ht.php.seen()) != before {
		t.Errorf("nested from php: %d %s, %d requests reached PHP", answer.status, answer.body, len(ht.php.seen())-before)
	}

	// Outside a host call, a Go call to PHP carries no scope, as before.
	client := ht.php.client(t, nil)
	if _, err := client.Call(context.Background(), "test", "echo", nil, nil); err != nil {
		t.Fatal(err)
	}
	seen = ht.php.seen()
	if strings.Contains(string(seen[len(seen)-1].Body), "scope") {
		t.Errorf("a plain call carries a scope: %s", seen[len(seen)-1].Body)
	}
}

func TestHostUserAndTenant(t *testing.T) {
	ht := newHostTest(t, nil)
	user := `"acting_as":{"guard":"web","id":7,"attributes":{"name":"Ada"}}`
	tenant := `"tenant":{"id":"acme","data":{"schema":"tenant_acme"}}`

	answer := ht.send(t, request{body: call("textkit", "whoami", "", user+","+tenant+`,"scope":{"chain":["php"]}`)})
	if answer.status != 200 || string(answer.result) != `{"chain":["php","go"],"data":{"schema":"tenant_acme"},"guard":"web","name":"Ada","tenant":"acme","user":"7"}` {
		t.Errorf("whoami: %d %s", answer.status, answer.body)
	}
	answer = ht.send(t, request{body: call("textkit", "whoami", "", `"acting_as":{"id":"u-1"},`+tenant)})
	if answer.status != 422 || answer.code() != "invalid_acting_as" {
		t.Errorf("an attribute the caller didn't send: %d %s", answer.status, answer.body)
	}

	for name, c := range map[string]struct {
		body   string
		status int
		code   string
	}{
		"no user":                 {call("textkit", "whoami", "", tenant), 401, "unauthenticated"},
		"no tenant":               {call("textkit", "whoami", "", user), 422, "invalid_context"},
		"a user where none":       {call("textkit", "shout", `{"text":"a"}`, user), 422, "invalid_acting_as"},
		"an id that's a float":    {call("textkit", "whoami", "", `"acting_as":{"id":7.5},`+tenant), 422, "invalid_acting_as"},
		"an unknown user key":     {call("textkit", "whoami", "", `"acting_as":{"id":7,"password":"x"},`+tenant), 422, "invalid_acting_as"},
		"an attribute object":     {call("textkit", "whoami", "", `"acting_as":{"id":7,"attributes":{"name":{}}},`+tenant), 422, "invalid_acting_as"},
		"a bad tenant id":         {call("textkit", "whoami", "", user+`,"tenant":{"id":"a b"}`), 422, "invalid_context"},
		"tenant data with a list": {call("textkit", "whoami", "", user+`,"tenant":{"id":"acme","data":{"hosts":[]}}`), 422, "invalid_context"},
	} {
		answer := ht.send(t, request{body: c.body})
		if answer.status != c.status || answer.code() != c.code {
			t.Errorf("%s: %d %s", name, answer.status, answer.body)
		}
	}

	answer = ht.send(t, request{body: call("textkit", "nobody", "", tenant)})
	if string(answer.result) != `{"tenant":false,"user":false}` {
		t.Errorf("a tenant a method doesn't run in is dropped: %s", answer.body)
	}
	answer = ht.send(t, request{body: call("textkit", "nobody", "", user)})
	if string(answer.result) != `{"tenant":false,"user":true}` {
		t.Errorf("an optional user: %s", answer.body)
	}
}

func TestHostIdempotencyKeys(t *testing.T) {
	ht := newHostTest(t, nil)
	key := func(k string) http.Header { return http.Header{"Idempotency-Key": {k}} }

	first := ht.send(t, request{body: call("textkit", "count", `{"note":"a"}`, `"scope":{"chain":["php"]}`), header: key("order-7")})
	again := ht.send(t, request{body: call("textkit", "count", `{"note":"a"}`, `"scope":{"chain":["rust"],"deadline":`+strconv.FormatInt(time.Now().Add(time.Minute).UnixMilli(), 10)+`}`), header: key("order-7")})
	if string(first.result) != "1" || string(again.result) != "1" || again.header.Get(HeaderReplayed) != "true" || !again.signed || first.header.Get(HeaderReplayed) != "" {
		t.Errorf("a repeat: %s %s %v", first.body, again.body, again.header)
	}
	other := ht.send(t, request{body: call("textkit", "count", `{"note":"b"}`, ""), header: key("order-7")})
	if other.status != 422 || other.code() != "idempotency_key_reused" {
		t.Errorf("other arguments: %d %s", other.status, other.body)
	}
	asUser := ht.send(t, request{body: call("textkit", "count", `{"note":"a"}`, `"acting_as":{"id":2}`), header: key("order-7")})
	if string(asUser.result) != "2" {
		t.Errorf("another user's key: %s", asUser.body)
	}
	if answer := ht.send(t, request{body: call("textkit", "file", "", ""), header: key("k")}); answer.status != 422 || answer.code() != "idempotency_unsupported" {
		t.Errorf("a download with a key: %d %s", answer.status, answer.body)
	}
	if answer := ht.send(t, request{body: call("textkit", "count", "", ""), header: key("a b")}); answer.status != 400 {
		t.Errorf("a bad key: %d %s", answer.status, answer.body)
	}
	refused := ht.send(t, request{body: call("textkit", "count", `{"note":1}`, ""), header: key("k2")})
	fixed := ht.send(t, request{body: call("textkit", "count", `{"note":"x"}`, ""), header: key("k2")})
	if refused.status != 422 || fixed.status != 200 {
		t.Errorf("a refusal isn't kept: %d %s, then %d %s", refused.status, refused.body, fixed.status, fixed.body)
	}

	done := make(chan hostAnswer)
	go func() { done <- ht.send(t, request{body: call("textkit", "hold", "", ""), header: key("held")}) }()
	time.Sleep(100 * time.Millisecond)
	busy := ht.send(t, request{body: call("textkit", "hold", "", ""), header: key("held")})
	close(ht.release)
	held := <-done
	if busy.status != 409 || busy.code() != "idempotency_in_progress" || string(held.result) != `"released"` {
		t.Errorf("in progress: %d %s; then %s", busy.status, busy.body, held.body)
	}
}

func TestHostDownloads(t *testing.T) {
	ht := newHostTest(t, nil)
	answer := ht.send(t, request{body: call("textkit", "file", "", "")})
	if answer.status != 200 || !answer.signed || string(answer.body) != "hello" || answer.header.Get("Content-Type") != "application/octet-stream" {
		t.Fatalf("file: %d %v %s", answer.status, answer.header, answer.body)
	}
	meta, err := base64.RawURLEncoding.DecodeString(answer.header.Get(HeaderDownload))
	if err != nil || string(meta) != `{"length":5,"name":"a.txt","type":"text/plain"}` {
		t.Errorf("meta %s %v", meta, err)
	}
}

func TestHostServesOverRealListeners(t *testing.T) {
	ht := newHostTest(t, func(cfg *HostConfig) { cfg.Allow = []string{"unix", "loopback"} })
	dir, err := os.MkdirTemp("", "bridge-host")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { os.RemoveAll(dir) })
	socket := filepath.Join(dir, "host.sock")
	unixListener, err := net.Listen("unix", socket)
	if err != nil {
		t.Fatal(err)
	}
	unixServer := &http.Server{Handler: ht.host, ReadHeaderTimeout: 5 * time.Second}
	go unixServer.Serve(unixListener)
	t.Cleanup(func() { unixServer.Close() })
	tcp := httptest.NewServer(ht.host)
	t.Cleanup(tcp.Close)

	clients := map[string]*http.Client{
		"tcp": tcp.Client(),
		"unix": {Transport: &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
			return (&net.Dialer{}).DialContext(ctx, "unix", socket)
		}}},
	}
	urls := map[string]string{"tcp": tcp.URL, "unix": "http://localhost"}
	for name, client := range clients {
		body := []byte(call("textkit", "shout", `{"text":"x"}`, ""))
		timestamp, nonce := strconv.FormatInt(time.Now().Unix(), 10), NewNonce()
		r, _ := http.NewRequest(http.MethodPost, urls[name]+"/_cognate-bridge/call", bytes.NewReader(body))
		r.Header.Set("Content-Type", "application/json")
		r.Header.Set(HeaderTimestamp, timestamp)
		r.Header.Set(HeaderNonce, nonce)
		r.Header.Set(HeaderSignature, ht.key.Sign(RequestPayload("POST", "call", timestamp, nonce, body)))
		response, err := client.Do(r)
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		answer, _ := io.ReadAll(response.Body)
		response.Body.Close()
		if response.StatusCode != 200 || string(answer) != `{"ok":true,"result":"X"}` || !ht.key.Verify(ResponsePayload(nonce, 200, answer), response.Header.Get(HeaderSignature)) {
			t.Errorf("%s: %d %s", name, response.StatusCode, answer)
		}
	}
}

// The digest the PHP app wrote into the example's schema is the one the Go host computes: the
// three canonical JSON writers agree.
func TestSchemaDigestMatchesPHPs(t *testing.T) {
	dir := repositoryDir(filepath.Join("crates", "cognate-bridge-gen", "tests", "fixtures", "medialibrary.schema.json"))
	if dir == "" {
		t.Skip("no repository checkout")
	}
	raw, err := os.ReadFile(filepath.Join(dir, "crates", "cognate-bridge-gen", "tests", "fixtures", "medialibrary.schema.json"))
	if err != nil {
		t.Fatal(err)
	}
	var declared struct {
		Digest string `json:"digest"`
	}
	if err := json.Unmarshal(raw, &declared); err != nil || declared.Digest == "" {
		t.Fatalf("the fixture: %v", err)
	}
	if digest, err := SchemaDigest(raw); err != nil || digest != declared.Digest {
		t.Errorf("digest %s, PHP wrote %s (%v)", digest, declared.Digest, err)
	}

	value, _ := decodeJSON([]byte(`{"b":[1,{"z":null,"a":"ü/\n\u0001\"\\"}],"a":{},"":1.0,"description":"x"}`))
	if got := string(canonicalJSON(value)); got != `{"":1.0,"a":{},"b":[1,{"a":"ü/\n\u0001\"\\","z":null}],"description":"x"}` {
		t.Errorf("canonical %s", got)
	}
}
