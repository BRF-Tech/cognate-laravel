package bridge

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"strconv"
	"sync"
	"time"
)

// UserAgent is the User-Agent of the client's own requests (calls, not forwards).
const UserAgent = "cognate-go-bridge"

// Client is the bridge to a PHP app over HTTP/1.1, on a Unix socket or TCP. It is safe for
// concurrent use; make one per app and share it.
//
// At most MaxConcurrency calls are in flight; the others wait up to QueueTimeout. Each attempt
// of a call has Timeout. Idempotent calls, and calls with an Idempotency-Key, are repeated up
// to Retries times after a transient error (see [IsTransient]), each time with a new nonce and
// signature. Connections are kept open and reused unless Pool is off.
type Client struct {
	cfg      Config
	endpoint endpoint
	key      SigningKey
	http     *http.Client
	calls    chan struct{}
	forwards chan struct{}

	mu            sync.Mutex
	sessionCookie string
}

// New returns a client with these settings, signing with a key derived from appKey (the
// APP_KEY both apps share).
func New(cfg Config, appKey string) (*Client, error) {
	key, err := DeriveKey(appKey)
	if err != nil {
		return nil, err
	}
	defaults := DefaultConfig("")
	if cfg.Prefix == "" {
		cfg.Prefix = defaults.Prefix
	}
	if cfg.Host == "" {
		cfg.Host = defaults.Host
	}
	if cfg.Timeout <= 0 {
		cfg.Timeout = defaults.Timeout
	}
	if cfg.QueueTimeout <= 0 {
		cfg.QueueTimeout = defaults.QueueTimeout
	}
	if cfg.MaxConcurrency <= 0 {
		cfg.MaxConcurrency = defaults.MaxConcurrency
	}
	if cfg.Retries < 0 {
		cfg.Retries = 0
	}
	if cfg.MaxResponse <= 0 {
		cfg.MaxResponse = defaults.MaxResponse
	}
	if cfg.PoolIdleTimeout <= 0 {
		cfg.PoolIdleTimeout = defaults.PoolIdleTimeout
	}
	if cfg.ForwardMaxBody <= 0 {
		cfg.ForwardMaxBody = defaults.ForwardMaxBody
	}
	if cfg.ForwardMaxConcurrency <= 0 {
		cfg.ForwardMaxConcurrency = defaults.ForwardMaxConcurrency
	}
	if err := cfg.ForwardGuard.load(appKey); err != nil {
		return nil, err
	}
	if len(cfg.Forward)+len(cfg.ForwardRoutes) > 0 {
		cfg.ForwardGuard.warnMissing()
	}
	cfg.ForwardGuard.Uploads = append(cfg.ForwardGuard.Uploads[:len(cfg.ForwardGuard.Uploads):len(cfg.ForwardGuard.Uploads)], "POST "+Livewire(appKey)+"/upload-file", "POST /livewire/upload-file")
	ep, err := parseEndpoint(cfg.URL, cfg.Host)
	if err != nil {
		return nil, err
	}

	return &Client{
		cfg:      cfg,
		endpoint: ep,
		key:      key,
		http:     &http.Client{Transport: newTransport(ep, cfg), CheckRedirect: noRedirects},
		calls:    make(chan struct{}, cfg.MaxConcurrency),
		forwards: make(chan struct{}, cfg.ForwardMaxConcurrency),
	}, nil
}

// Config returns the client's settings.
func (c *Client) Config() Config {
	return c.cfg
}

// CloseIdleConnections closes the pooled connections that are idle.
func (c *Client) CloseIdleConnections() {
	c.http.CloseIdleConnections()
}

// newTransport is the client's connection pool: one per PHP app, HTTP/1.1 only, no proxy from
// the environment, no transparent compression (a forwarded request carries the browser's own
// Accept-Encoding, and its answer goes back as PHP encoded it).
func newTransport(ep endpoint, cfg Config) *http.Transport {
	dialer := &net.Dialer{Timeout: cfg.Timeout, KeepAlive: 30 * time.Second}
	dial := dialer.DialContext
	if ep.socket != "" {
		socket := ep.socket
		dial = func(ctx context.Context, _, _ string) (net.Conn, error) {
			return dialer.DialContext(ctx, "unix", socket)
		}
	}
	slots := cfg.MaxConcurrency + cfg.ForwardMaxConcurrency

	return &http.Transport{
		Proxy:               nil,
		DialContext:         dial,
		DisableKeepAlives:   !cfg.Pool,
		DisableCompression:  true,
		MaxIdleConns:        slots,
		MaxIdleConnsPerHost: slots,
		IdleConnTimeout:     cfg.PoolIdleTimeout,
		ForceAttemptHTTP2:   false,
	}
}

// noRedirects keeps PHP's redirects as answers: a forwarded redirect goes to the browser, and
// the bridge's own endpoints never redirect.
func noRedirects(*http.Request, []*http.Request) error {
	return http.ErrUseLastResponse
}

// url returns the URL of a path on the PHP server: the base path, then path.
func (c *Client) url(path string) string {
	if c.endpoint.socket != "" {
		return "http://" + c.endpoint.host + path
	}

	return "http://" + c.endpoint.address + c.endpoint.base + path
}

// acquire waits for a slot of slots, up to the queue timeout.
func (c *Client) acquire(ctx context.Context, slots chan struct{}) (release func(), err error) {
	select {
	case slots <- struct{}{}:
		return sync.OnceFunc(func() { <-slots }), nil
	default:
	}

	timer := time.NewTimer(c.cfg.QueueTimeout)
	defer timer.Stop()
	select {
	case slots <- struct{}{}:
		return sync.OnceFunc(func() { <-slots }), nil
	case <-timer.C:
		return nil, &TimeoutError{After: c.cfg.QueueTimeout, Queued: true}
	case <-ctx.Done():
		return nil, ctx.Err()
	}
}

// An outgoing request: signed again on each attempt.
type outgoing struct {
	method   string
	endpoint string
	body     []byte
	headers  http.Header
	timeout  time.Duration
	retry    bool
}

// An answer is a call's verified result, with whether PHP replayed an Idempotency-Key's first
// outcome.
type answer struct {
	result   json.RawMessage
	replayed bool
}

// exchange waits for a slot, then sends the request, repeating it after transient errors when
// it may be repeated.
func (c *Client) exchange(ctx context.Context, out outgoing) (answer, error) {
	release, err := c.acquire(ctx, c.calls)
	if err != nil {
		return answer{}, err
	}
	defer release()

	attempts := 1
	if out.retry {
		attempts += c.cfg.Retries
	}
	timeout := out.timeout
	if timeout <= 0 {
		timeout = c.cfg.Timeout
	}

	for attempt := 1; ; attempt++ {
		result, err := c.once(ctx, out, timeout)
		if err == nil || attempt >= attempts || !IsTransient(err) || ctx.Err() != nil {
			return result, err
		}

		select {
		case <-time.After(backoff(attempt)):
		case <-ctx.Done():
			return answer{}, ctx.Err()
		}
	}
}

// backoff is the wait before attempt+1: 100 ms, doubling, at most a second.
func backoff(attempt int) time.Duration {
	wait := 50 * time.Millisecond << min(attempt, 5)

	return min(wait, time.Second)
}

// once signs and sends one attempt and reads its verified answer.
func (c *Client) once(parent context.Context, out outgoing, timeout time.Duration) (answer, error) {
	ctx, cancel := context.WithTimeout(parent, timeout)
	defer cancel()

	timestamp := strconv.FormatInt(time.Now().Unix(), 10)
	nonce := NewNonce()
	request, err := http.NewRequestWithContext(ctx, out.method, c.url("/"+c.cfg.Prefix+"/"+out.endpoint), bytes.NewReader(out.body))
	if err != nil {
		return answer{}, &ConfigError{Reason: "couldn't build the request: " + err.Error()}
	}
	if len(out.body) == 0 {
		request.Body, request.ContentLength = http.NoBody, 0
	}
	// net/http resends a replayable request by itself when a reused connection fails after it
	// was written (transport.go, shouldRetryRequest), with the same nonce, which PHP refuses as
	// nonce_reused: without GetBody a request with a body is never replayable there, and the
	// client's own retries sign each attempt anew.
	request.GetBody = nil
	request.Host = c.endpoint.host
	for name, values := range out.headers {
		request.Header[name] = values
	}
	request.Header.Set("Accept", "application/json")
	request.Header.Set("User-Agent", UserAgent)
	if len(out.body) > 0 {
		request.Header.Set("Content-Type", "application/json")
	}
	request.Header.Set(HeaderTimestamp, timestamp)
	request.Header.Set(HeaderNonce, nonce)
	request.Header.Set(HeaderSignature, c.key.Sign(RequestPayload(out.method, out.endpoint, timestamp, nonce, out.body)))

	response, err := c.http.Do(request)
	if err != nil {
		return answer{}, c.failure(parent, ctx, timeout, err)
	}
	defer response.Body.Close()

	body, err := io.ReadAll(io.LimitReader(response.Body, c.cfg.MaxResponse+1))
	if err != nil {
		return answer{}, c.failure(parent, ctx, timeout, err)
	}
	if int64(len(body)) > c.cfg.MaxResponse {
		return answer{}, &InvalidResponseError{Reason: fmt.Sprintf("the response is larger than %d bytes (COGNATE_BRIDGE_MAX_RESPONSE)", c.cfg.MaxResponse)}
	}

	result, err := c.read(response.StatusCode, response.Header, body, nonce)

	return answer{result: result, replayed: response.Header.Get(HeaderReplayed) == "true"}, err
}

// failure turns a failed exchange into the bridge's error: the caller's own cancellation as it
// is, the attempt's deadline as a timeout, anything else as a transport error.
func (c *Client) failure(parent, attempt context.Context, timeout time.Duration, err error) error {
	if parent.Err() != nil {
		return parent.Err()
	}
	if errors.Is(attempt.Err(), context.DeadlineExceeded) {
		return &TimeoutError{After: timeout}
	}

	return &TransportError{Err: err}
}

type envelope struct {
	OK     *bool           `json:"ok"`
	Result json.RawMessage `json:"result"`
	Error  *PhpError       `json:"error"`
}

// read checks an answer's signature and unwraps {"ok": true, "result": ...}. A signature must
// match when there is one; a success answer must have one. An unsigned error answer is PHP's
// refusal before it verified the request (401, 403, 404), or another server's.
func (c *Client) read(status int, header http.Header, body []byte, nonce string) (json.RawMessage, error) {
	success := status >= 200 && status < 300
	signature, signed := header[http.CanonicalHeaderKey(HeaderSignature)]
	if signed && (len(signature) != 1 || !c.key.Verify(ResponsePayload(nonce, status, body), signature[0])) {
		return nil, &InvalidResponseError{Reason: fmt.Sprintf("the %d response's signature doesn't match: is this the PHP app, with the same APP_KEY?", status)}
	}
	if success && !signed {
		return nil, &InvalidResponseError{Reason: fmt.Sprintf("the %d response isn't signed: is COGNATE_BRIDGE_URL the PHP app, with the bridge enabled?", status)}
	}

	var decoded envelope
	if err := json.Unmarshal(body, &decoded); err != nil || decoded.OK == nil {
		if status >= 502 && status <= 504 {
			return nil, &TransportError{Err: fmt.Errorf("HTTP %d from the PHP server", status)}
		}

		return nil, &InvalidResponseError{Reason: fmt.Sprintf("HTTP %d without a bridge body", status)}
	}

	switch {
	case *decoded.OK && success:
		if decoded.Result == nil {
			decoded.Result = json.RawMessage("null")
		}

		return decoded.Result, nil
	case !*decoded.OK && decoded.Error != nil && !success:
		decoded.Error.Status = status
		if string(decoded.Error.Details) == "null" {
			decoded.Error.Details = nil
		}

		return nil, decoded.Error
	}

	return nil, &InvalidResponseError{Reason: fmt.Sprintf("HTTP %d with a mismatched bridge body", status)}
}
