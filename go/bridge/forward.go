package bridge

import (
	"bytes"
	"context"
	"errors"
	"io"
	"log/slog"
	"net/http"
	"net/url"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode/utf8"

	"github.com/brf-tech/cognate-laravel/go/routematch"
	"go.laravel.com/routing"
	"go.laravel.com/web"
)

// ClientInfo is who sent a forwarded request, as the app sees it (behind trusted proxies, what
// they report). PHP takes the client's address, scheme and host only from here, signed.
type ClientInfo struct {
	// IP is the client's address.
	IP string
	// Secure is whether the client used HTTPS.
	Secure bool
	// Host is the host the client asked for, with a port when it isn't the scheme's default.
	Host string
}

// ForwardReplay is a differential-test replay (cargo cognate diff) that the app checked and
// passes on to PHP in the signed envelope, never as a header. Set it with [WithReplay] only
// after the checks PHP's own replay shim makes; a production request never carries one.
type ForwardReplay struct {
	// ActAs is X-Cognate-Replay-Act-As: "<guard>:<id>".
	ActAs *string `json:"act_as"`
	// Config is X-Cognate-Replay-Config, as text.
	Config *string `json:"config,omitempty"`
	// HTTPFakes is X-Cognate-Replay-Http-Fakes, as text.
	HTTPFakes *string `json:"http_fakes,omitempty"`
	// Now is X-Cognate-Replay-Now: an ISO 8601 time.
	Now *string `json:"now"`
	// Reconnect is X-Cognate-Replay-Reconnect: the harness rebuilt the database since the last request.
	Reconnect bool `json:"reconnect,omitempty"`
	// Token is X-Cognate-Replay-Token.
	Token string `json:"token"`
}

type replayKey struct{}

// WithReplay returns ctx whose forwarded requests carry replay in their envelope.
func WithReplay(ctx context.Context, replay *ForwardReplay) context.Context {
	return context.WithValue(ctx, replayKey{}, replay)
}

// forwardEnvelope is the X-Cognate-Bridge-Forward envelope, its keys in sorted order. The routing
// fields are left out when empty, so a forward without them keeps today's bytes.
type forwardEnvelope struct {
	Context    map[string]string `json:"context"`
	Fallback   string            `json:"fallback,omitempty"`
	For        string            `json:"for"`
	Host       string            `json:"host"`
	Length     *int64            `json:"length"`
	Proto      string            `json:"proto"`
	Replay     *ForwardReplay    `json:"replay,omitempty"`
	Replayable *bool             `json:"replayable,omitempty"`
	Route      string            `json:"route,omitempty"`
	Table      *TableRef         `json:"table,omitempty"`
}

// TableRef names the connector's signed routing table a forward was routed with.
type TableRef struct {
	Digest  string `json:"digest"`
	Version int64  `json:"version"`
}

// Routing is how the connector (Cognate docs/connector.md) routed a forwarded request: it goes
// in the signed envelope, and the PHP side checks it against its own copy of the table instead
// of its prefix list.
type Routing struct {
	// Table is the table the request was matched with.
	Table TableRef
	// Route is the ID of the PHP-owned route the connector matched; empty with a Fallback.
	Route string
	// Fallback says why PHP gets a request no route of its own was matched for: "unmatched",
	// "approx", "reroute:flash_pending" or "reroute:input".
	Fallback string
	// Replayable is whether the connector holds the whole body.
	Replayable bool
}

// hopByHop are the headers that belong to one connection (RFC 9110, 7.6.1), never forwarded.
var hopByHop = map[string]bool{
	"Connection":          true,
	"Keep-Alive":          true,
	"Proxy-Connection":    true,
	"Proxy-Authenticate":  true,
	"Proxy-Authorization": true,
	"Te":                  true,
	"Trailer":             true,
	"Transfer-Encoding":   true,
	"Upgrade":             true,
}

// clientClaims are the headers that claim to know the client: PHP learns the client only from
// the signed envelope, and refuses bridge requests that carry one of them.
var clientClaims = map[string]bool{
	"Forwarded":          true,
	"X-Forwarded-For":    true,
	"X-Forwarded-Host":   true,
	"X-Forwarded-Proto":  true,
	"X-Forwarded-Port":   true,
	"X-Forwarded-Prefix": true,
	"X-Real-Ip":          true,
	"X-Client-Ip":        true,
	"True-Client-Ip":     true,
	"Cf-Connecting-Ip":   true,
}

// connectionListed returns the header names a Connection header lists, canonical.
func connectionListed(header http.Header) map[string]bool {
	listed := map[string]bool{}
	for _, value := range header.Values("Connection") {
		for name := range strings.SplitSeq(value, ",") {
			if name = strings.TrimSpace(name); name != "" {
				listed[http.CanonicalHeaderKey(name)] = true
			}
		}
	}

	return listed
}

// isBridgeHeader reports an X-Cognate-* header, which a forward to PHP never carries.
func isBridgeHeader(name string) bool {
	return strings.HasPrefix(strings.ToLower(name), headerPrefixLowercase)
}

// isBridgeAnswerHeader reports the bridge's own and the replay's headers on PHP's answer (its
// signature, X-Cognate-Replay-Diff-Error), which never reach the browser. The connector's
// directives (X-Cognate-Directive, ...) stay: the connector reads them.
func isBridgeAnswerHeader(name string) bool {
	lower := strings.ToLower(name)

	return strings.HasPrefix(lower, "x-cognate-bridge-") || strings.HasPrefix(lower, "x-cognate-replay-")
}

// droppedOnRequest reports whether a browser header stays behind: hop-by-hop headers, client
// claims, the bridge's own headers, the host (it travels in the envelope), the length (set
// again) and Expect (the client's transport answers it).
func droppedOnRequest(name string, listed map[string]bool) bool {
	return hopByHop[name] || clientClaims[name] || isBridgeHeader(name) || listed[name] ||
		name == "Host" || name == "Content-Length" || name == "Expect"
}

// Forwarded is PHP's answer to a forwarded request: its status, its headers (without
// hop-by-hop headers and the bridge's own) and its body, streamed. Closing Body ends the
// exchange and frees its concurrency slot; always close it.
type Forwarded struct {
	Status int
	Header http.Header
	// Nonce is the forward's nonce, which a signed answer of PHP's is bound to.
	Nonce string
	Body  io.ReadCloser
}

// Forward sends a browser request whole to the PHP app's own routes (http_forward) and returns
// PHP's answer with its body still streaming. The request goes to /{prefix}/forward{target}
// with the signed envelope: client, host, scheme, body length, the PHP contexts of ctx
// ([InContext]) and a replay ([WithReplay]). The target is request.RequestURI, the path and
// query as the browser sent them.
//
// Refused before anything is sent ([*RefusedError]): a path outside Config.Forward (404), a "."
// or ".." segment, plain or percent-encoded (400), a body over ForwardMaxBody (413). A body
// with a length is streamed; a chunked one is read up to the limit and sent with a length,
// since PHP's built-in server can't read chunked bodies. Timeout covers the time to PHP's
// headers, not the body. An answer without PHP's signature for this request is an
// [*InvalidResponseError].
func (c *Client) Forward(ctx context.Context, request *http.Request, client ClientInfo) (*Forwarded, error) {
	return c.forward(ctx, request, client, nil, byRoute{})
}

// byRoute is a forward the PHP side accepts by its route list: the route's ID, or why the app
// can't tell the route.
type byRoute struct {
	route    string
	fallback string
}

func (b byRoute) String() string {
	if b.route != "" {
		return "the route " + strconv.Quote(b.route)
	}

	return "one of the forwarded routes (" + b.fallback + ")"
}

// ForwardRoute is [Client.Forward] for a request the app leaves to one PHP route, by the route's
// ID: its methods and URI as php artisan route:list shows them ("POST posts", "GET|HEAD posts"),
// with "//domain/" before the URI of a domain route. Config.ForwardRoutes must list the ID, and
// so must cognate-bridge.forward.routes on the PHP side, whose router must match the request to
// that very route; Config.Forward isn't consulted. PHP's refusal is an [*InvalidResponseError].
func (c *Client) ForwardRoute(ctx context.Context, request *http.Request, client ClientInfo, route string) (*Forwarded, error) {
	if !slices.Contains(c.cfg.ForwardRoutes, route) {
		return nil, &ConfigError{Reason: "the route " + strconv.Quote(route) + " isn't one of the routes forwarded to PHP"}
	}

	return c.forward(ctx, request, client, nil, byRoute{route: route})
}

// ForwardRouter is [Client.ForwardRoute] for a request whose route the app can't tell: PHP's
// router finds it, and it must be one cognate-bridge.forward.routes lists. fallback says why:
// "approx" (PHP may read the request in another way) or "unmatched" (the path is a forwarded
// route's and the method isn't: PHP answers 405, or OPTIONS).
func (c *Client) ForwardRouter(ctx context.Context, request *http.Request, client ClientInfo, fallback string) (*Forwarded, error) {
	if len(c.cfg.ForwardRoutes) == 0 {
		return nil, &ConfigError{Reason: "no route is forwarded to PHP"}
	}

	return c.forward(ctx, request, client, nil, byRoute{fallback: fallback})
}

// ForwardRouted is [Client.Forward] for a request the connector routed by its signed table: the
// envelope names the table, the route or the fallback, and Config.Forward isn't consulted (the
// PHP side checks the table). Dot segments and the body limit are refused as for Forward.
func (c *Client) ForwardRouted(ctx context.Context, request *http.Request, client ClientInfo, routing Routing) (*Forwarded, error) {
	return c.forward(ctx, request, client, &routing, byRoute{})
}

func (c *Client) forward(ctx context.Context, request *http.Request, client ClientInfo, routing *Routing, by byRoute) (*Forwarded, error) {
	named := by != byRoute{}
	if err := c.cfg.ForwardGuard.checkMethod(request.Method); err != nil {
		slog.Warn("PHP forward refused", "route", "forward", "rule", "method")
		return nil, err
	}
	target, err := targetOf(request)
	if err != nil {
		return nil, err
	}
	if !c.cfg.ForwardGuard.Disabled && request.RequestURI != "" && !strings.HasPrefix(request.RequestURI, "/") {
		// net/http has dropped the Host header by now, so nothing says whether the two hosts agree.
		slog.Warn("PHP forward refused", "route", "forward", "rule", "target")
		return nil, reject(http.StatusBadRequest, "target")
	}
	rawPath, query, hasQuery := strings.Cut(target, "?")
	path, err := url.PathUnescape(rawPath)
	report := func(rule string) {
		route := request.Method + " " + c.cfg.forwardPrefixFor(path)
		switch {
		case routing != nil && routing.Route != "":
			route = routing.Route
		case routing != nil:
			route = request.Method + " " + routing.Fallback
		case by.route != "":
			route = by.route
		case named:
			route = request.Method + " " + by.fallback
		}
		slog.Warn("PHP forward refused", "route", route, "rule", rule)
	}
	if (routing != nil || named) && c.cfg.ForwardGuard.Disabled {
		// Routed by the table or by name: decoded as PHP decodes it (rawurldecode), which keeps a "%" that
		// doesn't start an escape.
		path, err = RawURLDecode(rawPath), nil
	}
	if err != nil {
		report("path")
		return nil, &RefusedError{Status: http.StatusBadRequest, Reason: "the path isn't valid percent-encoding"}
	}
	if routing == nil && !named && !c.cfg.Forwards(path) {
		return nil, &RefusedError{Status: http.StatusNotFound, Reason: path + " isn't under a forwarded prefix (COGNATE_BRIDGE_FORWARD)"}
	}
	if hasDotSegment(rawPath) || hasDotSegment(path) {
		report("path")
		return nil, &RefusedError{Status: http.StatusBadRequest, Reason: "the path has a . or .. segment"}
	}

	release, err := c.acquire(ctx, c.forwards)
	if err != nil {
		return nil, err
	}
	handedOff := false
	defer func() {
		if !handedOff {
			release()
		}
	}()
	var matched string
	if routing != nil {
		matched = routing.Route
	}
	fields, body, length, err := c.checkedForward(ctx, request, client, path, matched)
	if err != nil {
		if refused, ok := errors.AsType[*RefusedError](err); ok {
			report(refused.Reason)
		}
		return nil, err
	}
	defer body.Close()

	envelope := forwardEnvelope{
		Context:  ContextsOf(ctx),
		Fallback: by.fallback,
		For:      client.IP,
		Host:     client.Host,
		Length:   length,
		Proto:    map[bool]string{true: "https", false: "http"}[client.Secure],
		Replay:   replayOf(ctx),
		Route:    by.route,
	}
	if routing != nil {
		table := routing.Table
		replayable := routing.Replayable
		envelope.Table = &table
		envelope.Route = routing.Route
		envelope.Fallback = routing.Fallback
		envelope.Replayable = &replayable
	}
	encoded, err := marshal(envelope)
	if err != nil {
		return nil, &ConfigError{Reason: "couldn't encode the forward envelope: " + err.Error()}
	}
	header := EncodeHeader(encoded)
	timestamp := strconv.FormatInt(time.Now().Unix(), 10)
	nonce := NewNonce()
	signature := c.key.Sign(ForwardPayload(request.Method, target, timestamp, nonce, header))

	handedOff = true
	exchange, cancel := context.WithCancel(ctx)
	done := sync.OnceFunc(func() {
		cancel()
		release()
	})

	out := &http.Request{
		Method: request.Method,
		URL: &url.URL{
			Scheme:     "http",
			Host:       c.endpoint.host,
			Opaque:     c.basePath() + "/" + c.cfg.Prefix + "/forward" + rawPath,
			RawQuery:   query,
			ForceQuery: hasQuery && query == "",
		},
		Proto:      "HTTP/1.1",
		ProtoMajor: 1,
		ProtoMinor: 1,
		Header:     fields,
		Host:       c.endpoint.host,
		Body:       body,
	}
	if c.endpoint.socket == "" {
		out.URL.Host = c.endpoint.address
	}
	out = out.WithContext(exchange)
	if _, sent := out.Header["User-Agent"]; !sent {
		// No User-Agent of the client's own: PHP sees what the browser sent.
		out.Header["User-Agent"] = nil
	}
	if length != nil {
		out.ContentLength = *length
	}
	if out.ContentLength == 0 {
		out.Body = http.NoBody
	}
	out.Header.Set(HeaderForward, header)
	out.Header.Set(HeaderTimestamp, timestamp)
	out.Header.Set(HeaderNonce, nonce)
	out.Header.Set(HeaderSignature, signature)

	timer := time.AfterFunc(c.cfg.Timeout, cancel)
	response, err := c.http.Do(out)
	inTime := timer.Stop()
	if err != nil || !inTime {
		if response != nil {
			response.Body.Close()
		}
		done()
		switch {
		case ctx.Err() != nil:
			return nil, ctx.Err()
		case !inTime:
			return nil, &TimeoutError{After: c.cfg.Timeout}
		}

		return nil, &TransportError{Err: err}
	}

	signatures := response.Header.Values(HeaderSignature)
	if len(signatures) != 1 || !c.key.Verify(ForwardResponsePayload(nonce, response.StatusCode), signatures[0]) {
		response.Body.Close()
		done()

		allowed := path + " under cognate-bridge.forward.prefixes"
		if routing != nil {
			allowed = "the connector's table loaded (cognate-bridge.connector.table)"
		}

		if named {
			allowed = "its routes in cognate-bridge.forward.routes"
		}

		return nil, &InvalidResponseError{Reason: "the forwarded request's " + strconv.Itoa(response.StatusCode) + " answer isn't signed by the PHP app: is the bridge enabled there, with the same APP_KEY, and " + allowed + "?"}
	}

	// PHP's refusal of the named route: nothing of it ran.
	if named && response.StatusCode == http.StatusConflict && response.Header.Get(HeaderCognateDirective) != "" {
		response.Body.Close()
		done()

		return nil, &InvalidResponseError{Reason: "PHP didn't take " + path + " for " + by.String() + ": does cognate-bridge.forward.routes list it, and does the PHP app still have the routes this app was generated from?"}
	}

	answer := ResponseHeaders(response.Header)

	return &Forwarded{
		Status: response.StatusCode,
		Header: answer,
		Nonce:  nonce,
		Body:   &forwardedBody{ReadCloser: response.Body, done: done},
	}, nil
}

// forwardedBody frees the forward's slot when it is closed.
type forwardedBody struct {
	io.ReadCloser
	done func()
}

func (b *forwardedBody) Close() error {
	err := b.ReadCloser.Close()
	b.done()

	return err
}

func (c *Client) basePath() string {
	if c.endpoint.socket != "" {
		return ""
	}

	return c.endpoint.base
}

func replayOf(ctx context.Context) *ForwardReplay {
	replay, _ := ctx.Value(replayKey{}).(*ForwardReplay)

	return replay
}

// ValidTarget reports whether a request target can be sent on as it is: PHP's server ends it at a "#",
// and refuses bytes that aren't UTF-8.
func ValidTarget(target string) bool {
	return utf8.ValidString(target) && !strings.Contains(target, "#")
}

// targetOf returns the path and query as the browser sent them.
func targetOf(request *http.Request) (string, error) {
	target := request.RequestURI
	if target == "" && request.URL != nil {
		target = request.URL.RequestURI()
	}
	if !ValidTarget(target) {
		return "", &RefusedError{Status: http.StatusBadRequest, Reason: "the request target isn't valid"}
	}
	if strings.HasPrefix(target, "/") {
		return target, nil
	}
	parsed, err := url.ParseRequestURI(target)
	if err != nil || parsed.Opaque != "" || !strings.HasPrefix(parsed.EscapedPath(), "/") {
		return "", &RefusedError{Status: http.StatusBadRequest, Reason: "the request target isn't a path"}
	}
	target = parsed.EscapedPath()
	if parsed.RawQuery != "" || parsed.ForceQuery {
		target += "?" + parsed.RawQuery
	}

	return target, nil
}

// forwardBody returns the body to send and its length: the browser's body when it has a
// length, a chunked body read up to the limit, and no body (length null) otherwise.
func (c *Client) forwardBody(request *http.Request) (io.ReadCloser, *int64, error) {
	limit := c.cfg.ForwardMaxBody
	tooLarge := &RefusedError{Status: http.StatusRequestEntityTooLarge, Reason: "the request body is larger than " + strconv.FormatInt(limit, 10) + " bytes (COGNATE_BRIDGE_FORWARD_MAX_BODY)"}
	chunked := len(request.TransferEncoding) > 0 || request.ContentLength < 0
	declared := !chunked && (request.ContentLength > 0 || request.Header.Get("Content-Length") != "")

	switch {
	case declared:
		if request.ContentLength > limit {
			return nil, nil, tooLarge
		}
		length := request.ContentLength
		body := request.Body
		if body == nil || length == 0 {
			body = http.NoBody
		}

		return io.NopCloser(body), &length, nil
	case chunked && request.Body != nil:
		read, err := io.ReadAll(io.LimitReader(request.Body, limit+1))
		if err != nil {
			return nil, nil, &TransportError{Err: errors.Join(errors.New("reading the request body"), err)}
		}
		if int64(len(read)) > limit {
			return nil, nil, tooLarge
		}
		length := int64(len(read))

		return io.NopCloser(bytes.NewReader(read)), &length, nil
	}

	return http.NoBody, nil, nil
}

// RequestHeaders returns a copy of a browser request's headers without those that stay behind on
// a forward: hop-by-hop headers and those Connection lists, client claims (Forwarded,
// X-Forwarded-*, X-Real-Ip, ...), every X-Cognate-* header (the bridge's, the replay's and the
// connector's), Host, Content-Length and
// Expect.
func RequestHeaders(header http.Header) http.Header {
	out := http.Header{}
	listed := connectionListed(header)
	for name, values := range header {
		if !droppedOnRequest(name, listed) {
			out[name] = append([]string(nil), values...)
		}
	}

	return out
}

// ResponseHeaders returns a copy of an answer's headers without hop-by-hop headers, those
// Connection lists, and the bridge's and the replay's headers (X-Cognate-Bridge-*,
// X-Cognate-Replay-*).
func ResponseHeaders(header http.Header) http.Header {
	out := http.Header{}
	listed := connectionListed(header)
	for name, values := range header {
		if strings.EqualFold(name, "X-Powered-By") || strings.EqualFold(name, "X-PHP-Version") || strings.EqualFold(name, "Server") && strings.Contains(strings.ToLower(strings.Join(values, " ")), "php") {
			continue
		}
		if !hopByHop[name] && !isBridgeAnswerHeader(name) && !listed[name] {
			out[name] = append([]string(nil), values...)
		}
	}

	return out
}

// IsHopByHop reports whether a canonical header name belongs to one connection (RFC 9110,
// 7.6.1); the names a Connection header lists are too.
func IsHopByHop(name string) bool {
	return hopByHop[name]
}

// IsClientClaim reports whether a canonical header name claims to know the client (Forwarded,
// X-Forwarded-*, X-Real-Ip, ...).
func IsClientClaim(name string) bool {
	return clientClaims[name]
}

// RawURLDecode decodes a path as PHP's rawurldecode does: every "%" and two hex digits is that
// byte, and anything else, a "%" that doesn't start an escape and "+" included, stays as it is.
func RawURLDecode(s string) string {
	return routematch.RawURLDecode(s)
}

// HasDotSegment reports whether a path has a "." or ".." segment, plain or percent-encoded.
func HasDotSegment(path string) bool {
	return hasDotSegment(path)
}

// hasDotSegment reports whether a path has a "." or ".." segment, plain or percent-encoded.
func hasDotSegment(path string) bool {
	for segment := range strings.SplitSeq(path, "/") {
		segment = strings.ReplaceAll(strings.ReplaceAll(segment, "%2e", "."), "%2E", ".")
		if segment == "." || segment == ".." {
			return true
		}
	}

	return false
}

// Forwarder is the Laravel Go middleware that forwards its route's requests to PHP and answers
// with PHP's answer, streamed: status, headers and every Set-Cookie as PHP sent them, the body
// as it comes. It must run on a route registered with routing.Router.Handle (a standard
// route), whose body Laravel Go leaves unread: [Client.ForwardRoutes] registers them. It never
// calls next.
//
// Refusals answer with their status: 404 through the app's error rendering, the others empty. A PHP
// app that can't be reached, doesn't answer in time or doesn't sign its answer, 502.
type Forwarder struct {
	Client *Client
}

// Handle implements web.Middleware.
func (f Forwarder) Handle(r *web.Request, _ web.Next) *web.Response {
	if !r.Route().Standard {
		return web.Fail(&web.Error{Status: http.StatusInternalServerError, Err: &ConfigError{Reason: "bridge.Forwarder runs on a standard route (routing.Router.Handle), whose body isn't parsed: use Client.ForwardRoutes"}})
	}

	return forwarded(r, func(client ClientInfo) (*Forwarded, error) {
		return f.Client.Forward(r, r.Request, client)
	})
}

// AnswerRoute answers a request with the PHP route of this ID ([Client.ForwardRoute]), streamed
// as [Forwarder] streams it: for a route the app has but leaves to PHP. Call it before anything
// reads the body.
func (c *Client) AnswerRoute(r *web.Request, route string) *web.Response {
	return forwarded(r, func(client ClientInfo) (*Forwarded, error) {
		return c.ForwardRoute(r, r.Request, client, route)
	})
}

// AnswerRouter is [Client.AnswerRoute] for a request whose route only PHP's router can tell
// ([Client.ForwardRouter]).
func (c *Client) AnswerRouter(r *web.Request, fallback string) *web.Response {
	return forwarded(r, func(client ClientInfo) (*Forwarded, error) {
		return c.ForwardRouter(r, r.Request, client, fallback)
	})
}

// forwarded is PHP's answer to r as send returns it, or the error a forward answers with.
func forwarded(r *web.Request, send func(client ClientInfo) (*Forwarded, error)) *web.Response {
	// Laravel Go reads 2 MiB of a body and 16 MiB of a multipart one. The forward has its own limits,
	// on a request that leaves before the router as on ForwardRoutes.
	r.SetLimits(web.Limits{Body: web.NoLimit, Uploads: web.NoLimit})
	answer, err := send(ClientInfo{IP: r.IP(), Secure: r.IsSecure(), Host: r.Host})
	if err != nil {
		if refused, ok := errors.AsType[*RefusedError](err); ok {
			switch refused.Status {
			case 400, 405, 413, 415, 501:
				res := web.Stream(func(io.Writer) error { return nil })
				res.Status = refused.Status
				return res
			}
			return web.Fail(&web.Error{Status: refused.Status})
		}

		return web.Fail(&web.Error{Status: http.StatusBadGateway, Err: err})
	}
	// HEAD and responses without a body never run the stream callback.
	closeBody := sync.OnceFunc(func() { answer.Body.Close() })
	r.AfterResponse(closeBody)

	res := web.Stream(func(w io.Writer) error {
		defer closeBody()
		_, err := io.CopyBuffer(w, answer.Body, make([]byte, 32<<10))

		return err
	})
	res.Status = answer.Status
	res.Header = answer.Header
	if _, typed := res.Header["Content-Type"]; !typed {
		// PHP sent no Content-Type: the Go server mustn't guess one.
		res.Header["Content-Type"] = nil
	}

	return res
}

// unreachable is the handler of the forwarded routes: Forwarder answers before it.
var unreachable = http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
	http.Error(w, "the bridge's Forwarder middleware didn't run", http.StatusInternalServerError)
})

// ForwardRoutes registers the forwarded prefixes (Config.Forward, COGNATE_BRIDGE_FORWARD) on
// route as standard routes for every method: each prefix itself and every path below it
// ({path...}), a prefix ending in "$" only its exact path, and "/" every path no other route
// has. Register them on the bare router (laravel.Routes.Bare), outside the web group: its
// EncryptCookies would rewrite the PHP app's cookies and StartSession and the CSRF check
// would run on PHP's requests. middleware runs before the forward, such as one that resolves a
// tenant into the request's context ([InContext]).
//
// The routes have no body limit of Laravel Go's (its default is 2 MiB, Limits.Body) and no
// route timeout: ForwardMaxBody and Timeout apply instead.
func (c *Client) ForwardRoutes(route *routing.Router, middleware ...web.Middleware) {
	forwarded := route.
		Limits(web.Limits{Body: web.NoLimit, Uploads: web.NoLimit}).
		Timeout(-1).
		Middleware(append(append([]web.Middleware(nil), middleware...), Forwarder{Client: c})...)

	for _, pattern := range ForwardPatterns(c.cfg.Forward) {
		forwarded.Handle(pattern, unreachable)
	}
}

// ForwardPatterns returns the route patterns that cover prefixes, each once: a prefix and
// "{prefix}/{path...}", the exact path of a prefix ending in "$", and "/{path...}" for "/".
func ForwardPatterns(prefixes []string) []string {
	var patterns []string
	seen := map[string]bool{}
	add := func(pattern string) {
		if !seen[pattern] {
			seen[pattern] = true
			patterns = append(patterns, pattern)
		}
	}
	for _, prefix := range prefixes {
		switch exact, isExact := strings.CutSuffix(prefix, "$"); {
		case isExact:
			add(exact)
		case prefix == "/":
			add("/{path...}")
		default:
			add(prefix)
			add(prefix + "/{path...}")
		}
	}

	return patterns
}
