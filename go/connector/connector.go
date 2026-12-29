// Package connector is Cognate's connector (Cognate docs/connector.md): one routing layer behind
// the web server and in front of the PHP app and the generated apps. It matches every request
// once, before any app's middleware, against a signed routing table compiled from the PHP app's
// routes (cognate.routes/1), the way Laravel's router matches it, and passes the raw request to
// the route's owner: to PHP in the bridge's signed forward, to a generated app as a plain upstream
// that trusts the connector as its proxy. PHP is the universal fallback: unmatched and doubtful
// requests go there, and so does a request its owner answers with a signed reroute (pending flash
// in PHP's session).
package connector

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"strconv"
	"strings"
	"sync/atomic"
	"time"
	"unicode/utf8"

	"github.com/brf-tech/cognate-laravel/go/bridge"
	"github.com/brf-tech/cognate-laravel/go/internal/once"
)

// HealthPath is the connector's own health endpoint, answered only to a direct local peer.
const HealthPath = "/_cognate/health"

// Config holds the connector's settings ([ConfigFromEnv]).
type Config struct {
	// Listen is where the connector listens: unix:///path.sock or host:port.
	Listen string
	// Table is the signed routing table's path.
	Table string
	// AppKey and PreviousKeys are the apps' APP_KEY and APP_PREVIOUS_KEYS.
	AppKey       string
	PreviousKeys []string
	// AppEnv is APP_ENV: replay mode refuses production.
	AppEnv string
	// TrustedProxies are the peers whose forwarding headers count: "unix", addresses, CIDRs.
	TrustedProxies []string
	// Timeout is the time to an app's answer headers.
	Timeout time.Duration
	// HealthInterval is the time between probes; DownAfter the failed probes before an app is
	// down.
	HealthInterval time.Duration
	DownAfter      int
	// MaxBody is the largest request body.
	MaxBody int64
	// ReplayMaxBody is the largest body held for a reroute or a method override.
	ReplayMaxBody int64
	// PHPConcurrency is how many forwards to PHP may be in flight.
	PHPConcurrency int
	// MaxInputVars is PHP's max_input_vars.
	MaxInputVars int
	// Replay turns the differential test's replay intake on, with ReplayMarker's token.
	Replay       bool
	ReplayMarker string
	// Logger logs; slog's default when nil.
	Logger *slog.Logger
}

// ConfigFromEnv reads the COGNATE_CONNECTOR_* variables, APP_KEY, APP_PREVIOUS_KEYS and APP_ENV.
// A value that doesn't parse is an error, never a default.
func ConfigFromEnv(get func(string) string) (Config, error) {
	cfg := Config{
		Listen:         strings.TrimSpace(get("COGNATE_CONNECTOR_LISTEN")),
		Table:          strings.TrimSpace(get("COGNATE_CONNECTOR_TABLE")),
		AppKey:         get("APP_KEY"),
		AppEnv:         get("APP_ENV"),
		Timeout:        10 * time.Second,
		HealthInterval: 2 * time.Second,
		DownAfter:      3,
		MaxBody:        64 << 20,
		ReplayMaxBody:  1 << 20,
		PHPConcurrency: 64,
		MaxInputVars:   1000,
		ReplayMarker:   strings.TrimSpace(get("COGNATE_CONNECTOR_REPLAY_MARKER")),
	}
	for _, key := range strings.Split(get("APP_PREVIOUS_KEYS"), ",") {
		if key = strings.TrimSpace(key); key != "" {
			cfg.PreviousKeys = append(cfg.PreviousKeys, key)
		}
	}
	for _, proxy := range strings.Split(get("COGNATE_CONNECTOR_TRUSTED_PROXIES"), ",") {
		if proxy = strings.TrimSpace(proxy); proxy != "" {
			cfg.TrustedProxies = append(cfg.TrustedProxies, proxy)
		}
	}
	seconds := func(name string, into *time.Duration) error {
		value := strings.TrimSpace(get(name))
		if value == "" {
			return nil
		}
		parsed, err := strconv.ParseFloat(value, 64)
		if err != nil || parsed <= 0 || parsed > 86400 {
			return &ConfigError{Reason: fmt.Sprintf("%s=%q isn't a number of seconds", name, value)}
		}
		*into = time.Duration(parsed * float64(time.Second))

		return nil
	}
	integer := func(name string, into *int64) error {
		value := strings.TrimSpace(get(name))
		if value == "" {
			return nil
		}
		parsed, err := strconv.ParseInt(value, 10, 64)
		if err != nil || parsed <= 0 {
			return &ConfigError{Reason: fmt.Sprintf("%s=%q isn't a positive whole number", name, value)}
		}
		*into = parsed

		return nil
	}
	var downAfter, concurrency, maxInputVars = int64(cfg.DownAfter), int64(cfg.PHPConcurrency), int64(cfg.MaxInputVars)
	errs := []error{
		seconds("COGNATE_CONNECTOR_TIMEOUT", &cfg.Timeout),
		seconds("COGNATE_CONNECTOR_HEALTH_INTERVAL", &cfg.HealthInterval),
		integer("COGNATE_CONNECTOR_DOWN_AFTER", &downAfter),
		integer("COGNATE_CONNECTOR_MAX_BODY", &cfg.MaxBody),
		integer("COGNATE_CONNECTOR_REPLAY_MAX_BODY", &cfg.ReplayMaxBody),
		integer("COGNATE_CONNECTOR_PHP_CONCURRENCY", &concurrency),
		integer("COGNATE_CONNECTOR_PHP_MAX_INPUT_VARS", &maxInputVars),
	}
	switch replay := strings.TrimSpace(get("COGNATE_CONNECTOR_REPLAY")); replay {
	case "", "0":
	case "1":
		cfg.Replay = true
	default:
		errs = append(errs, &ConfigError{Reason: fmt.Sprintf("COGNATE_CONNECTOR_REPLAY=%q: 1 or nothing", replay)})
	}
	cfg.DownAfter, cfg.PHPConcurrency, cfg.MaxInputVars = int(downAfter), int(concurrency), int(maxInputVars)
	if cfg.Listen == "" {
		errs = append(errs, &ConfigError{Reason: "COGNATE_CONNECTOR_LISTEN is not set"})
	}
	if cfg.Table == "" {
		errs = append(errs, &ConfigError{Reason: "COGNATE_CONNECTOR_TABLE is not set"})
	}
	if cfg.AppKey == "" {
		errs = append(errs, &ConfigError{Reason: "APP_KEY is not set"})
	}

	return cfg, errors.Join(errs...)
}

// Connector is the routing layer: an http.Handler.
type Connector struct {
	cfg       Config
	table     *Table
	matcher   *Matcher
	php       *bridge.Client
	phpKeys   []bridge.SigningKey
	upstreams map[string]*upstream
	health    map[string]*appHealth
	trust     *trust
	replay    *replayIntake
	log       *slog.Logger
}

// upstream is a generated app reached as a plain HTTP upstream.
type upstream struct {
	name      string
	app       App
	network   string
	address   string
	urlHost   string
	transport *once.Transport
	keys      []bridge.SigningKey
	// healthRoute is the table's route for the health path, which the probe names in
	// X-Cognate-Route as every request to the app does; "" when the table has none.
	healthRoute string
	// healthRefused: a probe was answered 409 (logged once).
	healthRefused atomic.Bool
}

// New loads and checks the table and builds the connector. Anything it can't use refuses the
// start: a table that doesn't verify, a regex that doesn't compile, an address that doesn't
// parse, a replay marker that isn't one.
func New(cfg Config) (*Connector, error) {
	if cfg.Logger == nil {
		cfg.Logger = slog.Default()
	}
	keys, err := TableKeys(cfg.AppKey, cfg.PreviousKeys)
	if err != nil {
		return nil, err
	}
	table, err := LoadTable(cfg.Table, keys)
	if err != nil {
		return nil, err
	}
	matcher, err := NewMatcher(table, MatcherOptions{AppKey: cfg.AppKey, MaxOverrideBody: cfg.ReplayMaxBody, MaxInputVars: cfg.MaxInputVars})
	if err != nil {
		return nil, err
	}
	trusted, err := parseTrust(cfg.TrustedProxies)
	if err != nil {
		return nil, err
	}
	c := &Connector{
		cfg:       cfg,
		table:     table,
		matcher:   matcher,
		upstreams: map[string]*upstream{},
		health:    map[string]*appHealth{},
		trust:     trusted,
		log:       cfg.Logger,
	}

	phpApp := table.Apps[PHP]
	bridgeCfg := bridge.DefaultConfig(phpApp.URL)
	if phpApp.Prefix != "" {
		bridgeCfg.Prefix = strings.Trim(phpApp.Prefix, "/")
	}
	bridgeCfg.Timeout = cfg.Timeout
	bridgeCfg.ForwardMaxBody = cfg.MaxBody
	bridgeCfg.ForwardMaxConcurrency = cfg.PHPConcurrency
	bridgeCfg.MaxConcurrency = 2
	if err := configurePHPGuard(&bridgeCfg, table, c.log); err != nil {
		return nil, err
	}
	if c.php, err = bridge.New(bridgeCfg, cfg.AppKey); err != nil {
		return nil, err
	}
	if c.phpKeys, err = derivedKeys(bridge.ContextRequest, cfg.AppKey, cfg.PreviousKeys); err != nil {
		return nil, err
	}
	c.health[PHP] = &appHealth{up: true}

	for name, app := range table.Apps {
		if app.Via != ViaUpstream {
			continue
		}
		up, err := newUpstream(name, app, cfg)
		if err != nil {
			return nil, err
		}
		c.upstreams[name] = up
		c.health[name] = &appHealth{up: true}
		if app.Health != "" {
			// The probe names the route the table has for the health path, as every request the
			// app gets from the connector names its route: a generated app behind the connector
			// refuses a request that names none.
			decision := matcher.Decide(Request{Method: http.MethodGet, Target: app.Health, Host: up.urlHost, Header: http.Header{}, Body: newBody(nil, 0)})
			up.healthRoute = decision.Route
			if up.healthRoute == "" {
				cfg.Logger.Warn("the health path names no route of the table: the probes go without X-Cognate-Route, and an app behind the connector answers them 409, which still counts as alive", "app", name, "health", app.Health)
			}
		}
	}

	if cfg.Replay {
		if c.replay, err = loadReplay(cfg.ReplayMarker, cfg.AppEnv); err != nil {
			return nil, err
		}
	}

	return c, nil
}

func newUpstream(name string, app App, cfg Config) (*upstream, error) {
	up := &upstream{name: name, app: app}
	switch {
	case strings.HasPrefix(app.URL, "unix://"):
		up.network, up.address, up.urlHost = "unix", strings.TrimPrefix(app.URL, "unix://"), "localhost"
		if !strings.HasPrefix(up.address, "/") {
			return nil, &ConfigError{Reason: fmt.Sprintf("the upstream %q: write a Unix socket as unix:///absolute/path.sock", name)}
		}
	case strings.HasPrefix(app.URL, "http://"):
		parsed, err := url.Parse(app.URL)
		if err != nil || parsed.Host == "" || parsed.Port() == "" || (parsed.Path != "" && parsed.Path != "/") || parsed.RawQuery != "" {
			return nil, &ConfigError{Reason: fmt.Sprintf("the upstream %q: %q isn't http://host:port", name, app.URL)}
		}
		up.network, up.address, up.urlHost = "tcp", parsed.Host, parsed.Host
	default:
		return nil, &ConfigError{Reason: fmt.Sprintf("the upstream %q: %q is neither http://host:port nor unix:///path.sock", name, app.URL)}
	}
	if app.Health != "" && !strings.HasPrefix(app.Health, "/") {
		return nil, &ConfigError{Reason: fmt.Sprintf("the upstream %q's health path %q doesn't start with /", name, app.Health)}
	}
	dialer := &net.Dialer{Timeout: cfg.Timeout, KeepAlive: 30 * time.Second}
	network, address := up.network, up.address
	up.transport = once.New(&http.Transport{
		Proxy: nil,
		DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
			return dialer.DialContext(ctx, network, address)
		},
		DisableCompression:    true,
		MaxIdleConns:          256,
		MaxIdleConnsPerHost:   256,
		IdleConnTimeout:       once.IdleTimeout,
		ResponseHeaderTimeout: cfg.Timeout,
		ForceAttemptHTTP2:     false,
	})
	var err error
	for i, value := range append([]string{cfg.AppKey}, cfg.PreviousKeys...) {
		key, keyErr := bridge.PeerKey(value, app.Audience)
		if keyErr != nil {
			if i == 0 {
				err = keyErr
			}

			continue
		}
		up.keys = append(up.keys, key)
	}

	return up, err
}

// Start probes every app once, then keeps probing them until ctx ends.
func (c *Connector) Start(ctx context.Context) {
	c.probeAll(ctx)
	go c.watch(ctx)
}

// Table is the table the connector routes by.
func (c *Connector) Table() *Table {
	return c.table
}

// ServeHTTP implements http.Handler.
func (c *Connector) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	p := peerOf(r)
	if r.URL.Path == HealthPath && r.Method == http.MethodGet && p.loopback() && !proxied(r.Header) {
		c.serveHealth(w)

		return
	}
	client, err := c.trust.clientOf(r)
	if err != nil {
		c.fail(w, http.StatusBadRequest, err)

		return
	}
	if r.Method == http.MethodTrace {
		// Neither Laravel nor the generated apps answer it.
		c.fail(w, http.StatusMethodNotAllowed, errors.New("TRACE isn't forwarded"))

		return
	}
	var replay *bridge.ForwardReplay
	if c.replay != nil {
		replay, err = c.replay.take(r, p)
		if err != nil {
			w.Header().Set(headerDiffError, err.Error())
			c.fail(w, http.StatusForbidden, err)

			return
		}
	}
	for name := range r.Header {
		lower := strings.ToLower(name)
		if strings.HasPrefix(lower, headerPrefixLowercase) {
			delete(r.Header, name)
		}
	}
	for _, name := range forwardingHeaders {
		r.Header.Del(name)
	}

	target := r.RequestURI
	if !strings.HasPrefix(target, "/") {
		c.fail(w, http.StatusBadRequest, errors.New("the request target isn't a path"))

		return
	}
	if !bridge.ValidTarget(target) {
		c.fail(w, http.StatusBadRequest, errors.New("the request target has a # or isn't UTF-8"))

		return
	}
	rawPath, _, _ := strings.Cut(target, "?")
	if !utf8.ValidString(bridge.RawURLDecode(rawPath)) {
		c.fail(w, http.StatusBadRequest, errors.New("the path isn't UTF-8"))

		return
	}
	if bridge.HasDotSegment(rawPath) || bridge.HasDotSegment(bridge.RawURLDecode(rawPath)) {
		c.fail(w, http.StatusBadRequest, errors.New("the path has a . or .. segment"))

		return
	}
	if r.ContentLength > c.cfg.MaxBody {
		c.fail(w, http.StatusRequestEntityTooLarge, fmt.Errorf("the body is larger than %d bytes", c.cfg.MaxBody))

		return
	}
	if r.Body != nil && r.Body != http.NoBody {
		r.Body = http.MaxBytesReader(w, r.Body, c.cfg.MaxBody)
	}
	b := newBody(r.Body, r.ContentLength)
	decision := c.matcher.Decide(Request{
		Method: r.Method,
		Target: target,
		Host:   client.Host,
		Secure: client.Secure,
		Header: r.Header,
		Body:   b,
	})
	c.log.Debug("routed", "method", r.Method, "owner", decision.Owner, "route", decision.Route, "fallback", decision.Fallback, "why", decision.Why)

	switch {
	case decision.Owner == PHP:
		c.toPHP(w, r, decision, client, b, replay)
	case isUpgrade(r.Header):
		c.tunnel(w, r, decision, client)
	default:
		c.toUpstream(w, r, decision, client, b, replay)
	}
}

// proxied reports whether a request came through a proxy.
func proxied(header http.Header) bool {
	for _, name := range forwardingHeaders {
		if _, ok := header[name]; ok {
			return true
		}
	}

	return false
}

// isUpgrade reports whether a request asks to switch protocols (a WebSocket).
func isUpgrade(header http.Header) bool {
	if header.Get("Upgrade") == "" {
		return false
	}
	for _, token := range listValues(header, "Connection") {
		if strings.EqualFold(token, "upgrade") {
			return true
		}
	}

	return false
}

// fail answers with a status of the connector's own and no detail; the log has the reason.
func (c *Connector) fail(w http.ResponseWriter, status int, err error) {
	if status >= 500 {
		c.log.Warn("answered "+strconv.Itoa(status), "error", err)
	} else {
		c.log.Info("answered "+strconv.Itoa(status), "error", err)
	}
	w.Header().Set("Content-Type", "text/plain; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(status)
	fmt.Fprintln(w, http.StatusText(status))
}

// toPHP forwards a request to PHP in the bridge's signed envelope, with the table, the route or
// the fallback.
func (c *Connector) toPHP(w http.ResponseWriter, r *http.Request, decision Decision, client bridge.ClientInfo, b *body, replay *bridge.ForwardReplay) {
	if !c.up(PHP) {
		c.fail(w, http.StatusBadGateway, errors.New("php is down"))

		return
	}
	ctx := r.Context()
	if replay != nil {
		ctx = bridge.WithReplay(ctx, replay)
	}
	out := r.Clone(ctx)
	out.Body = b.reader()
	out.ContentLength = b.contentLength()
	if b.eof {
		out.TransferEncoding = nil
	}
	routing := bridge.Routing{
		Table:      c.table.Ref(),
		Route:      decision.Route,
		Fallback:   decision.Fallback,
		Replayable: b.eof,
	}
	answer, err := c.php.ForwardRouted(ctx, out, client, routing)
	if err != nil {
		if refused, ok := errors.AsType[*bridge.RefusedError](err); ok {
			c.fail(w, refused.Status, err)

			return
		}
		c.fail(w, http.StatusBadGateway, err)

		return
	}
	directive, err := directiveOf(answer.Header, c.phpKeys, answer.Nonce, answer.Status)
	switch {
	case err != nil:
		answer.Body.Close()
		c.fail(w, http.StatusBadGateway, fmt.Errorf("php's answer: %w", err))

		return
	case directive != nil && directive.Kind == KindError:
		answer.Body.Close()
		c.fail(w, http.StatusBadGateway, fmt.Errorf("php refused the forward: %s (expected %q, matched %q)", directive.Code, directive.Expected, directive.Matched))

		return
	case directive != nil && directive.Kind == KindReroute:
		answer.Body.Close()
		c.fail(w, http.StatusBadGateway, errors.New("php answered with a reroute: php is the fallback and never reroutes"))

		return
	case directive != nil:
		c.log.Warn("ignored an unknown directive", "kind", directive.Kind, "from", PHP)
	}
	servedBy := PHP
	if decision.Fallback != "" {
		servedBy += "; " + decision.Fallback
	}
	c.write(w, answer.Status, answer.Header, answer.Body, servedBy)
}

// reroutes are the reasons an app may send a request back for, and the fallback PHP gets it with.
var reroutes = map[string]string{"flash_pending": FallbackReroute, "input": FallbackInput}

// multipartForm reports whether a request's body is a multipart form.
func multipartForm(header http.Header) bool {
	media, _, _ := strings.Cut(header.Get("Content-Type"), ";")

	return strings.HasPrefix(asciiLower(strings.TrimSpace(media)), "multipart/")
}

// toUpstream sends a request to a generated app as its proxy. A signed reroute to PHP in its
// answer sends the request, held whole, to PHP instead.
func (c *Connector) toUpstream(w http.ResponseWriter, r *http.Request, decision Decision, client bridge.ClientInfo, b *body, replay *bridge.ForwardReplay) {
	up := c.upstreams[decision.Owner]
	if up == nil || !c.up(decision.Owner) {
		c.fail(w, http.StatusBadGateway, fmt.Errorf("%s is down", decision.Owner))

		return
	}
	held := (decision.Session || decision.Input) && b.whole(c.cfg.ReplayMaxBody)
	if decision.Input && (!held || multipartForm(r.Header)) {
		// The app reads neither: it would send the request back, and only a held one can be sent
		// again.
		c.toPHP(w, r, Decision{Owner: PHP, Fallback: FallbackInput}, client, b, replay)

		return
	}
	nonce := bridge.NewNonce()
	response, err := up.send(r, client, b, decision.Route, nonce, held, replay, c.replay != nil)
	if err != nil {
		c.fail(w, http.StatusBadGateway, fmt.Errorf("%s: %w", decision.Owner, err))

		return
	}
	directive, err := directiveOf(response.Header, up.keys, nonce, response.StatusCode)
	switch {
	case err != nil:
		response.Body.Close()
		c.fail(w, http.StatusBadGateway, fmt.Errorf("%s's answer: %w", decision.Owner, err))

		return
	case directive != nil && directive.Kind == KindReroute:
		response.Body.Close()
		fallback, known := reroutes[directive.Reason]
		if directive.To != PHP || !known || response.StatusCode != http.StatusConflict {
			c.fail(w, http.StatusBadGateway, fmt.Errorf("%s sent a reroute that isn't to php for a known reason with 409", decision.Owner))

			return
		}
		if !held {
			c.fail(w, http.StatusBadGateway, fmt.Errorf("%s sent a reroute for a request whose body isn't held", decision.Owner))

			return
		}
		c.log.Info("rerouted", "from", decision.Owner, "route", decision.Route, "reason", directive.Reason)
		c.toPHP(w, r, Decision{Owner: PHP, Fallback: fallback}, client, b, replay)

		return
	case directive != nil && directive.Kind == KindError:
		response.Body.Close()
		c.fail(w, http.StatusBadGateway, fmt.Errorf("%s refused the request: %s", decision.Owner, directive.Code))

		return
	case directive != nil:
		c.log.Warn("ignored an unknown directive", "kind", directive.Kind, "from", decision.Owner)
	}
	c.write(w, response.StatusCode, answerHeaders(response.Header), response.Body, decision.Owner)
}

// send is the request to the upstream: the client's own method, target, headers and body, the
// client in X-Forwarded-For, -Proto and -Host (none in replay mode, where the client is the
// local harness and the upstream's shim refuses forwarding headers), the forward's nonce and
// whether the body is held.
func (up *upstream) send(r *http.Request, client bridge.ClientInfo, b *body, route, nonce string, replayable bool, replay *bridge.ForwardReplay, replayMode bool) (*http.Response, error) {
	rawPath, query, hasQuery := strings.Cut(r.RequestURI, "?")
	header := bridge.RequestHeaders(r.Header)
	if _, sent := header["User-Agent"]; !sent {
		header["User-Agent"] = nil
	}
	if replayMode {
		if replay != nil {
			replayHeaders(header, replay)
		}
	} else {
		proto := "http"
		if client.Secure {
			proto = "https"
		}
		header.Set("X-Forwarded-For", client.IP)
		header.Set("X-Forwarded-Proto", proto)
		header.Set("X-Forwarded-Host", client.Host)
	}
	header.Set(HeaderNonce, nonce)
	header.Set(HeaderReplayable, map[bool]string{true: "1", false: "0"}[replayable])
	header.Set(HeaderRoute, RouteHeader(route))
	length := b.contentLength()
	out := &http.Request{
		Method:        r.Method,
		URL:           &url.URL{Scheme: "http", Host: up.urlHost, Opaque: rawPath, RawQuery: query, ForceQuery: hasQuery && query == ""},
		Proto:         "HTTP/1.1",
		ProtoMajor:    1,
		ProtoMinor:    1,
		Header:        header,
		Host:          client.Host,
		Body:          b.reader(),
		ContentLength: length,
	}
	if length == 0 {
		out.Body = http.NoBody
	}

	return up.transport.RoundTrip(out.WithContext(r.Context()))
}

// tunnel passes a protocol switch (a WebSocket) to its upstream owner, with no directives.
func (c *Connector) tunnel(w http.ResponseWriter, r *http.Request, decision Decision, client bridge.ClientInfo) {
	up := c.upstreams[decision.Owner]
	if up == nil || !c.up(decision.Owner) {
		c.fail(w, http.StatusBadGateway, fmt.Errorf("%s is down", decision.Owner))

		return
	}
	replayMode := c.replay != nil
	nonce := bridge.NewNonce()
	proxy := &httputil.ReverseProxy{
		Rewrite: func(pr *httputil.ProxyRequest) {
			pr.Out.URL.Scheme = "http"
			pr.Out.URL.Host = up.urlHost
			pr.Out.Host = client.Host
			for _, name := range forwardingHeaders {
				pr.Out.Header.Del(name)
			}
			// The upgrade can't be replayed to PHP: the app sees the route, a nonce and
			// Replayable 0.
			pr.Out.Header.Set(HeaderNonce, nonce)
			pr.Out.Header.Set(HeaderReplayable, "0")
			pr.Out.Header.Set(HeaderRoute, RouteHeader(decision.Route))
			if !replayMode {
				proto := "http"
				if client.Secure {
					proto = "https"
				}
				pr.Out.Header.Set("X-Forwarded-For", client.IP)
				pr.Out.Header.Set("X-Forwarded-Proto", proto)
				pr.Out.Header.Set("X-Forwarded-Host", client.Host)
			}
		},
		Transport:     up.transport,
		FlushInterval: -1,
		ErrorHandler: func(w http.ResponseWriter, _ *http.Request, err error) {
			c.fail(w, http.StatusBadGateway, fmt.Errorf("%s (tunnel): %w", decision.Owner, err))
		},
		ModifyResponse: func(response *http.Response) error {
			// A directive answers an upgrade (a route mismatch): nothing to tunnel, a 502.
			if response.Header.Get(HeaderDirective) != "" || response.Header.Get(HeaderDirectiveSignature) != "" {
				directive, err := directiveOf(response.Header, up.keys, nonce, response.StatusCode)
				if err != nil {
					return err
				}

				return errDirective("the upgrade was answered with a directive (" + directive.Kind + " " + directive.Code + ")")
			}
			for name := range response.Header {
				if strings.HasPrefix(strings.ToLower(name), headerPrefixLowercase) {
					delete(response.Header, name)
				}
			}

			return nil
		},
	}
	proxy.ServeHTTP(w, r)
}

// answerHeaders is an upstream's answer headers without hop-by-hop headers, those Connection
// lists, and the connector's own.
func answerHeaders(header http.Header) http.Header {
	out := http.Header{}
	listed := map[string]bool{}
	for _, name := range listValues(header, "Connection") {
		listed[http.CanonicalHeaderKey(name)] = true
	}
	for name, values := range header {
		if bridge.IsHopByHop(name) || listed[name] || strings.HasPrefix(strings.ToLower(name), headerPrefixLowercase) {
			continue
		}
		out[name] = values
	}

	return out
}

// write streams an answer to the client, flushing as it comes.
func (c *Connector) write(w http.ResponseWriter, status int, header http.Header, body io.ReadCloser, servedBy string) {
	defer body.Close()
	out := w.Header()
	for name, values := range header {
		if strings.HasPrefix(strings.ToLower(name), headerPrefixLowercase) {
			continue
		}
		out[name] = values
	}
	if _, typed := header["Content-Type"]; !typed {
		// The app sent no Content-Type: Go mustn't guess one.
		out["Content-Type"] = nil
	}
	if c.replay != nil {
		out.Set(HeaderServedBy, servedBy)
	}
	w.WriteHeader(status)
	flusher := http.NewResponseController(w)
	buf := make([]byte, 32<<10)
	for {
		n, err := body.Read(buf)
		if n > 0 {
			if _, werr := w.Write(buf[:n]); werr != nil {
				return
			}
			_ = flusher.Flush()
		}
		if err != nil {
			if !errors.Is(err, io.EOF) {
				c.log.Warn("an answer's body broke off", "error", err)
			}

			return
		}
	}
}

// serveHealth answers /_cognate/health: the table and each app's state; 503 when an app is
// down.
func (c *Connector) serveHealth(w http.ResponseWriter) {
	apps := map[string]state{}
	status := http.StatusOK
	for name, h := range c.health {
		apps[name] = h.state()
		if !apps[name].Up {
			status = http.StatusServiceUnavailable
		}
	}
	body, _ := json.Marshal(map[string]any{
		"format": Format,
		"table":  c.table.Ref(),
		"apps":   apps,
	})
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(status)
	w.Write(append(body, '\n'))
}

// Listen opens the configured listener: a TCP address, or a Unix socket whose stale file (a
// socket nothing answers on) is replaced. Another file at that path refuses the start.
func Listen(address string) (net.Listener, error) {
	path, isUnix := strings.CutPrefix(address, "unix://")
	if !isUnix {
		return net.Listen("tcp", address)
	}
	if !strings.HasPrefix(path, "/") {
		return nil, &ConfigError{Reason: "write a Unix socket as unix:///absolute/path.sock"}
	}
	if info, err := os.Lstat(path); err == nil {
		if info.Mode()&os.ModeSocket == 0 {
			return nil, &ConfigError{Reason: path + " exists and isn't a socket"}
		}
		if conn, err := net.DialTimeout("unix", path, time.Second); err == nil {
			conn.Close()

			return nil, &ConfigError{Reason: path + " is in use by another process"}
		}
		if err := os.Remove(path); err != nil {
			return nil, err
		}
	}

	return net.Listen("unix", path)
}
