package bridge

import (
	"bytes"
	"context"
	"crypto/hmac"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/netip"
	"regexp"
	"runtime/debug"
	"slices"
	"strconv"
	"strings"
	"time"

	"go.laravel.com/cache"
)

// A Host serves Go packages to the other apps of a mixed app (Cognate docs/bridge-peers.md): the
// PHP app and a Laravel Rust app call them as they call PHP's #[Expose] methods, over the
// bridge's protocol, cognate.bridge/1, with GET health, GET schema and POST call under the
// prefix. It is an http.Handler for a listener of its own (a Unix socket or loopback), never a
// route of the app's router: no middleware runs before it.
//
// Every request goes through the bridge's checks: an unsigned request is answered like a path
// the host doesn't have; only a Unix socket, loopback or a listed CIDR, and never a request
// carrying a forwarding header; size limits; a signature under the host's audience key within
// MaxSkew, and a nonce accepted once, in a store shared by every process of the host; strict
// arguments. Every answer to a verified request is signed, bound to its nonce.
//
// The adapters it serves are what `cargo cognate bridge adapters --host go` writes from a
// cognate.bridge-adapters/2 manifest: the registry and the schema.
type Host struct {
	cfg      HostConfig
	keys     []SigningKey
	store    cache.Store
	allow    []netip.Prefix
	unix     bool
	schema   json.RawMessage
	digest   string
	services map[string]map[string]*Method
}

// HostConfig holds a host's settings. The zero value of each field is its default.
type HostConfig struct {
	// Name is the host's name in call chains (scope.chain): "go".
	Name string
	// Audience is the key audience callers sign for: [AudienceGo].
	Audience string
	// Prefix is the routes' prefix, without slashes: "_cognate-bridge".
	Prefix string
	// Allow lists who may call: "unix" (a peer on a Unix socket), "loopback", and CIDRs such
	// as "10.0.0.0/8". Default: unix and loopback.
	Allow []string
	// MaxBody is the largest request body, in bytes: 1 MiB.
	MaxBody int64
	// MaxSkew is how far a request's timestamp may be from the host's clock: 30 s.
	MaxSkew time.Duration
	// Timeout is a call's budget when its method declares none: 10 s.
	Timeout time.Duration
	// MaxTimeout caps every call's budget: 60 s.
	MaxTimeout time.Duration
	// IdempotencyTTL is how long an Idempotency-Key's outcome is kept: 10 minutes.
	IdempotencyTTL time.Duration
	// Store keeps the nonces and the Idempotency-Key outcomes. Required, and shared by every
	// process of the host: a database or Redis store, or one declared with [SharedStore].
	Store cache.Store
	// PreviousKeys are earlier APP_KEY values (APP_PREVIOUS_KEYS): requests signed under them
	// still verify during a key rotation.
	PreviousKeys []string
	// AppContext gives the methods that touch the app's database (db: read or write) the
	// app's scope, such as (*laravel.App).Context. A method with db: none never gets it: its
	// package runs without a database, and any use of one fails the call. Required when a
	// method touches the database.
	AppContext func(context.Context) context.Context
	// Logger gets what the host withholds from callers: package errors, panics and their
	// stacks, store failures. Default: slog.Default().
	Logger *slog.Logger
	// Now is the host's clock: time.Now.
	Now func() time.Time
}

// Adapters is a manifest's Go-hosted adapters as `cargo cognate bridge adapters --host go`
// writes them: the schema (in the PHP app's schema format, with its canonical digest) and the
// services the host dispatches calls to.
type Adapters struct {
	// Schema is the schema document, schema.json as written.
	Schema []byte
	// Services are the adapter services.
	Services []Service
}

// A Service is one adapter service: its methods.
type Service struct {
	Name    string
	Methods []Method
}

// A Method is one exposed method of a service, as the manifest declares it.
type Method struct {
	// Name is the exposed name.
	Name string
	// Idempotent marks the method safe to repeat: callers retry it.
	Idempotent bool
	// ActingAs is "none", "optional" or "required": whether a call names a user.
	ActingAs string
	// Context is "none" or "tenant": whether a call runs in the caller's tenant.
	Context string
	// DB is "none", "read" or "write": whether the package touches the app's database.
	DB string
	// Timeout is the call's budget; zero: HostConfig.Timeout.
	Timeout time.Duration
	// Download marks a method whose result is a [Download].
	Download bool
	// Errors are the package errors that cross as a bridge code.
	Errors []DeclaredError
	// Run makes the call: it reads the arguments from call, calls the package with ctx, and
	// returns the result (a [Download] for a download method).
	Run func(ctx context.Context, call *Call) (any, error)
}

var (
	plainName   = regexp.MustCompile(`^[a-z][a-z0-9]*(?:[-_][a-z0-9]+)*$`)
	nonceFormat = regexp.MustCompile(`^[A-Za-z0-9_-]{16,128}$`)
	timeFormat  = regexp.MustCompile(`^[0-9]{1,12}$`)
	signFormat  = regexp.MustCompile(`^[0-9a-f]{64}$`)
	tenantID    = regexp.MustCompile(`^[A-Za-z0-9_.:@-]{1,191}$`)
	guardName   = regexp.MustCompile(`^[A-Za-z0-9_.-]{1,64}$`)
	keyFormat   = regexp.MustCompile(`^[A-Za-z0-9_.:-]{1,200}$`)
)

// NewHost returns a host serving adapters to callers that sign with appKey's key for the
// host's audience. It refuses to start without a shared store, with a schema whose digest
// doesn't match its content or that names other methods than the registry, and with a method
// that touches the database but no AppContext.
func NewHost(cfg HostConfig, appKey string, adapters *Adapters) (*Host, error) {
	cfg = withHostDefaults(cfg)
	if !plainName.MatchString(cfg.Name) {
		return nil, &ConfigError{Reason: fmt.Sprintf("HostConfig.Name %q isn't a plain lowercase name", cfg.Name)}
	}
	key, err := PeerKey(appKey, cfg.Audience)
	if err != nil {
		return nil, err
	}
	keys := []SigningKey{key}
	for _, previous := range cfg.PreviousKeys {
		if previous == "" {
			continue
		}
		previousKey, err := PeerKey(previous, cfg.Audience)
		if err != nil {
			return nil, err
		}
		keys = append(keys, previousKey)
	}
	store, err := checkStore(cfg.Store)
	if err != nil {
		return nil, err
	}

	h := &Host{cfg: cfg, keys: keys, store: store, services: map[string]map[string]*Method{}}
	for _, entry := range cfg.Allow {
		switch entry {
		case "unix":
			h.unix = true
		case "loopback":
			h.allow = append(h.allow, netip.MustParsePrefix("127.0.0.0/8"), netip.MustParsePrefix("::1/128"))
		default:
			prefix, err := netip.ParsePrefix(entry)
			if err != nil {
				return nil, &ConfigError{Reason: fmt.Sprintf("HostConfig.Allow: %q is neither unix, loopback nor a CIDR", entry)}
			}
			h.allow = append(h.allow, prefix.Masked())
		}
	}
	if err := h.load(adapters); err != nil {
		return nil, err
	}

	return h, nil
}

func withHostDefaults(cfg HostConfig) HostConfig {
	if cfg.Name == "" {
		cfg.Name = "go"
	}
	if cfg.Audience == "" {
		cfg.Audience = AudienceGo
	}
	if cfg.Prefix == "" {
		cfg.Prefix = "_cognate-bridge"
	}
	cfg.Prefix = strings.Trim(cfg.Prefix, "/")
	if cfg.Allow == nil {
		cfg.Allow = []string{"unix", "loopback"}
	}
	if cfg.MaxBody <= 0 {
		cfg.MaxBody = 1 << 20
	}
	if cfg.MaxSkew <= 0 {
		cfg.MaxSkew = 30 * time.Second
	}
	if cfg.Timeout <= 0 {
		cfg.Timeout = 10 * time.Second
	}
	if cfg.MaxTimeout <= 0 {
		cfg.MaxTimeout = 60 * time.Second
	}
	if cfg.IdempotencyTTL <= 0 {
		cfg.IdempotencyTTL = 10 * time.Minute
	}
	if cfg.Logger == nil {
		cfg.Logger = slog.Default()
	}
	if cfg.Now == nil {
		cfg.Now = time.Now
	}

	return cfg
}

// load checks the adapters against their schema and indexes the methods.
func (h *Host) load(adapters *Adapters) error {
	if adapters == nil {
		return &ConfigError{Reason: "the host has no adapters"}
	}
	var schema struct {
		Protocol string `json:"protocol"`
		Digest   string `json:"digest"`
		Services map[string]struct {
			Methods map[string]json.RawMessage `json:"methods"`
		} `json:"services"`
	}
	if err := json.Unmarshal(adapters.Schema, &schema); err != nil {
		return &ConfigError{Reason: "the adapters' schema isn't JSON: " + err.Error()}
	}
	if schema.Protocol != Protocol {
		return &ConfigError{Reason: fmt.Sprintf("the adapters' schema is for %q, not %s", schema.Protocol, Protocol)}
	}
	digest, err := SchemaDigest(adapters.Schema)
	if err != nil {
		return &ConfigError{Reason: "the adapters' schema: " + err.Error()}
	}
	if schema.Digest != digest {
		return &ConfigError{Reason: fmt.Sprintf("the adapters' schema says %s but hashes to %s: was it edited by hand?", schema.Digest, digest)}
	}

	needsApp := false
	for i := range adapters.Services {
		service := &adapters.Services[i]
		if _, ok := h.services[service.Name]; ok {
			return &ConfigError{Reason: fmt.Sprintf("the service %q is registered twice", service.Name)}
		}
		methods := map[string]*Method{}
		for j := range service.Methods {
			method := &service.Methods[j]
			if method.Run == nil {
				return &ConfigError{Reason: fmt.Sprintf("%s.%s has no Run", service.Name, method.Name)}
			}
			if _, ok := methods[method.Name]; ok {
				return &ConfigError{Reason: fmt.Sprintf("%s.%s is registered twice", service.Name, method.Name)}
			}
			if !slices.Contains([]string{"none", "optional", "required"}, method.ActingAs) ||
				!slices.Contains([]string{"none", "tenant"}, method.Context) ||
				!slices.Contains([]string{"none", "read", "write"}, method.DB) {
				return &ConfigError{Reason: fmt.Sprintf("%s.%s: acting_as, context or db isn't one the bridge knows", service.Name, method.Name)}
			}
			needsApp = needsApp || method.DB != "none"
			methods[method.Name] = method
		}
		h.services[service.Name] = methods
	}

	for name, service := range schema.Services {
		for method := range service.Methods {
			if h.services[name][method] == nil {
				return &ConfigError{Reason: fmt.Sprintf("the schema has %s.%s, which the registry doesn't", name, method)}
			}
		}
	}
	for name, methods := range h.services {
		for method := range methods {
			if _, ok := schema.Services[name].Methods[method]; !ok {
				return &ConfigError{Reason: fmt.Sprintf("the registry has %s.%s, which the schema doesn't", name, method)}
			}
		}
	}
	if needsApp && h.cfg.AppContext == nil {
		return &ConfigError{Reason: "a method touches the app's database (db: read or write), so the host needs HostConfig.AppContext"}
	}

	h.schema = adapters.Schema
	h.digest = digest

	return nil
}

// SchemaDigest returns the digest of the schema the host serves.
func (h *Host) SchemaDigest() string {
	return h.digest
}

// A verified request: the nonce and the key that verified it, for signing the answer.
type verified struct {
	nonce string
	key   SigningKey
}

// ServeHTTP answers GET health, GET schema and POST call under the prefix.
func (h *Host) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	if !h.signedHeaders(r) {
		h.write(w, nil, refusal(http.StatusNotFound, "not_found", "The bridge has no such endpoint."))

		return
	}
	if err := h.checkTransport(r); err != nil {
		h.write(w, nil, err)

		return
	}
	endpoint, ok := strings.CutPrefix(r.URL.Path, "/"+h.cfg.Prefix+"/")
	want := map[string]string{"health": http.MethodGet, "schema": http.MethodGet, "call": http.MethodPost}[endpoint]
	if !ok || want == "" {
		h.write(w, nil, refusal(http.StatusNotFound, "not_found", "The bridge has no such endpoint."))

		return
	}
	if r.Method != want {
		h.write(w, nil, refusal(http.StatusMethodNotAllowed, "method_not_allowed", "The endpoint does not accept this HTTP method."))

		return
	}
	body, err := h.readBody(r)
	if err != nil {
		h.write(w, nil, err)

		return
	}
	v, err := h.verify(r, endpoint, body)
	if err != nil {
		h.write(w, nil, err)

		return
	}

	switch endpoint {
	case "health":
		h.ok(w, v, map[string]any{
			"protocol":           Protocol,
			"host":               h.cfg.Name,
			"audience":           h.cfg.Audience,
			"schema_digest":      h.digest,
			"max_execution_time": 0,
			"max_timeout_ms":     h.cfg.MaxTimeout.Milliseconds(),
			"session_cookie":     "",
		})
	case "schema":
		h.ok(w, v, h.schema)
	default:
		h.call(w, r, v, body)
	}
}

func (h *Host) signedHeaders(r *http.Request) bool {
	for _, name := range []string{HeaderTimestamp, HeaderNonce, HeaderSignature} {
		if _, ok := r.Header[http.CanonicalHeaderKey(name)]; ok {
			return true
		}
	}

	return false
}

// checkTransport takes only a Unix socket's peer, loopback and the allowed CIDRs, read from the
// connection's own address, and never a request that came through a proxy.
func (h *Host) checkTransport(r *http.Request) *hostError {
	for name := range r.Header {
		if clientClaims[http.CanonicalHeaderKey(name)] {
			return refusal(http.StatusForbidden, "transport_not_allowed", "The bridge does not accept proxied requests.")
		}
	}
	if r.RemoteAddr == "" || r.RemoteAddr == "@" {
		if h.unix {
			return nil
		}
	} else if host, _, err := net.SplitHostPort(r.RemoteAddr); err == nil {
		if address, err := netip.ParseAddr(host); err == nil {
			address = address.Unmap()
			for _, prefix := range h.allow {
				if prefix.Contains(address) {
					return nil
				}
			}
		}
	}

	return refusal(http.StatusForbidden, "transport_not_allowed", "The bridge only accepts requests over a Unix socket or from an allowed address.")
}

func (h *Host) readBody(r *http.Request) ([]byte, *hostError) {
	tooLarge := refusal(http.StatusRequestEntityTooLarge, "body_too_large", "The request body is too large.")
	if r.ContentLength > h.cfg.MaxBody {
		return nil, tooLarge
	}
	body, err := io.ReadAll(io.LimitReader(r.Body, h.cfg.MaxBody+1))
	if err != nil {
		return nil, refusal(http.StatusBadRequest, "bad_request", "The request body couldn't be read.")
	}
	if int64(len(body)) > h.cfg.MaxBody {
		return nil, tooLarge
	}

	return body, nil
}

// verify checks the signature headers against the request (the method, the endpoint, the
// timestamp, the nonce, the body), the timestamp against the clock, and that the nonce is new.
func (h *Host) verify(r *http.Request, endpoint string, body []byte) (*verified, *hostError) {
	timestamp := r.Header.Get(HeaderTimestamp)
	nonce := r.Header.Get(HeaderNonce)
	signature := strings.ToLower(r.Header.Get(HeaderSignature))
	if timestamp == "" || nonce == "" || signature == "" {
		return nil, refusal(http.StatusUnauthorized, "signature_missing", "The request is not signed.")
	}
	if !timeFormat.MatchString(timestamp) || !nonceFormat.MatchString(nonce) || !signFormat.MatchString(signature) {
		return nil, refusal(http.StatusUnauthorized, "signature_invalid", "The request signature is malformed.")
	}
	seconds, _ := strconv.ParseInt(timestamp, 10, 64)
	if skew := h.cfg.Now().Sub(time.Unix(seconds, 0)); skew > h.cfg.MaxSkew || skew < -h.cfg.MaxSkew {
		return nil, refusal(http.StatusUnauthorized, "signature_expired", "The request signature has expired.")
	}

	payload := RequestPayload(r.Method, endpoint, timestamp, nonce, body)
	expected, _ := hex.DecodeString(signature)
	var match *SigningKey
	for i := range h.keys {
		// Every key is compared, so the time taken doesn't tell which one matched.
		if hmac.Equal(mac(h.keys[i].key[:], []byte(payload)), expected) && match == nil {
			match = &h.keys[i]
		}
	}
	if match == nil {
		return nil, refusal(http.StatusUnauthorized, "signature_invalid", "The request signature is invalid.")
	}
	fresh, err := h.useNonce(r.Context(), nonce)
	if err != nil {
		return nil, h.storeFailed(err)
	}
	if !fresh {
		return nil, refusal(http.StatusUnauthorized, "nonce_reused", "The request nonce was already used.")
	}

	return &verified{nonce: nonce, key: *match}, nil
}

// incoming is a call's body: {service, method, args, acting_as?, tenant?, scope?}.
type incoming struct {
	service, method string
	args            map[string]json.RawMessage
	user            *PeerUser
	tenant          *PeerTenant
	deadline        time.Time
	chain           []string
	fingerprint     string
}

func (h *Host) parse(body []byte) (*incoming, *hostError) {
	badRequest := func(message string) (*incoming, *hostError) {
		return nil, refusal(http.StatusBadRequest, "bad_request", message)
	}
	if !json.Valid(body) {
		return badRequest("The request body is not valid JSON.")
	}
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(body, &fields); err != nil || fields == nil {
		return badRequest("The request body must be a JSON object.")
	}
	for name := range fields {
		switch name {
		case "service", "method", "args", "acting_as", "tenant", "scope":
		case "context":
			return nil, refusal(http.StatusUnprocessableEntity, "invalid_context", "A Go host takes the caller's `tenant`, not PHP contexts.")
		default:
			return badRequest(fmt.Sprintf("The call has an unknown key `%s`.", name))
		}
	}

	in := &incoming{args: map[string]json.RawMessage{}}
	if json.Unmarshal(fields["service"], &in.service) != nil || json.Unmarshal(fields["method"], &in.method) != nil || in.service == "" || in.method == "" {
		return badRequest("`service` and `method` must be strings.")
	}
	if raw, ok := fields["args"]; ok && string(raw) != "{}" {
		if json.Unmarshal(raw, &in.args) != nil || in.args == nil {
			return nil, refusal(http.StatusUnprocessableEntity, "invalid_arguments", "`args` must be an object of named arguments.")
		}
	}
	if raw, ok := fields["acting_as"]; ok && string(raw) != "null" {
		user, err := parseUser(raw)
		if err != nil {
			return nil, err
		}
		in.user = user
	}
	if raw, ok := fields["tenant"]; ok && string(raw) != "null" {
		tenant, err := parseTenant(raw)
		if err != nil {
			return nil, err
		}
		in.tenant = tenant
	}
	if raw, ok := fields["scope"]; ok {
		if err := in.parseScope(raw); err != nil {
			return nil, err
		}
	}

	// The fingerprint of an Idempotency-Key call: the call without its scope, which a retry
	// carries anew.
	delete(fields, "scope")
	whole, _ := decodeJSON(mustMarshal(fields))
	in.fingerprint = SHA256Hex(canonicalJSON(whole))

	return in, nil
}

func mustMarshal(v any) []byte {
	raw, err := marshal(v)
	if err != nil {
		return []byte("null")
	}

	return raw
}

func parseUser(raw json.RawMessage) (*PeerUser, *hostError) {
	invalid := func(message string) (*PeerUser, *hostError) {
		return nil, refusal(http.StatusUnprocessableEntity, "invalid_acting_as", message)
	}
	value, err := decodeJSON(raw)
	object, ok := value.(map[string]any)
	if err != nil || !ok {
		return invalid("`acting_as` must be an object with an `id`, and an optional `guard` and `attributes`.")
	}
	user := &PeerUser{Attributes: map[string]any{}}
	for name, item := range object {
		switch name {
		case "guard":
			guard, ok := item.(string)
			if !ok || !guardName.MatchString(guard) {
				return invalid("`acting_as.guard` must be a guard name.")
			}
			user.Guard = guard
		case "id":
			switch id := item.(type) {
			case json.Number:
				if strings.ContainsAny(id.String(), ".eE") {
					return invalid("`acting_as.id` must be an integer or a non-empty string.")
				}
				user.ID = json.RawMessage(id.String())
			case string:
				if id == "" || len(id) > 191 {
					return invalid("`acting_as.id` must be an integer or a non-empty string.")
				}
				user.ID = mustMarshal(id)
			default:
				return invalid("`acting_as.id` must be an integer or a non-empty string.")
			}
		case "attributes":
			attributes, ok := item.(map[string]any)
			if !ok {
				return invalid("`acting_as.attributes` must be an object.")
			}
			for key, attribute := range attributes {
				switch attribute.(type) {
				case string, json.Number, bool, nil:
					user.Attributes[key] = attribute
				default:
					return invalid(fmt.Sprintf("`acting_as.attributes.%s` must be a scalar.", key))
				}
			}
		default:
			return invalid(fmt.Sprintf("`acting_as` has an unknown key `%s`.", name))
		}
	}
	if user.ID == nil {
		return invalid("`acting_as.id` must be an integer or a non-empty string.")
	}

	return user, nil
}

func parseTenant(raw json.RawMessage) (*PeerTenant, *hostError) {
	invalid := func(message string) (*PeerTenant, *hostError) {
		return nil, refusal(http.StatusUnprocessableEntity, "invalid_context", message)
	}
	value, err := decodeJSON(raw)
	object, ok := value.(map[string]any)
	if err != nil || !ok {
		return invalid("`tenant` must be an object with an `id` and optional `data`.")
	}
	tenant := &PeerTenant{Data: map[string]any{}}
	for name, item := range object {
		switch name {
		case "id":
			id, ok := item.(string)
			if !ok || !tenantID.MatchString(id) {
				return invalid("`tenant.id` must be 1 to 191 characters from A-Z, a-z, 0-9 and `_ . : @ -`.")
			}
			tenant.ID = id
		case "data":
			data, ok := item.(map[string]any)
			if !ok {
				return invalid("`tenant.data` must be an object.")
			}
			for key, entry := range data {
				switch entry.(type) {
				case string, json.Number, bool, nil:
					tenant.Data[key] = entry
				default:
					return invalid(fmt.Sprintf("`tenant.data.%s` must be a scalar.", key))
				}
			}
		default:
			return invalid(fmt.Sprintf("`tenant` has an unknown key `%s`.", name))
		}
	}
	if tenant.ID == "" {
		return invalid("`tenant.id` is required.")
	}

	return tenant, nil
}

// parseScope reads {deadline?, chain?}: the deadline in Unix milliseconds, and the apps already
// waiting on the call, outermost first, each a plain name.
func (in *incoming) parseScope(raw json.RawMessage) *hostError {
	invalid := refusal(http.StatusBadRequest, "bad_request", "`scope` must be an object with a `deadline` (Unix milliseconds) and a `chain` of app names.")
	value, err := decodeJSON(raw)
	object, ok := value.(map[string]any)
	if err != nil || !ok {
		return invalid
	}
	for name, item := range object {
		switch name {
		case "deadline":
			number, ok := item.(json.Number)
			if !ok {
				return invalid
			}
			ms, err := number.Int64()
			if err != nil || ms <= 0 {
				return invalid
			}
			in.deadline = time.UnixMilli(ms)
		case "chain":
			items, ok := item.([]any)
			if !ok || len(items) > 16 {
				return invalid
			}
			for _, entry := range items {
				name, ok := entry.(string)
				if !ok || !plainName.MatchString(name) {
					return invalid
				}
				in.chain = append(in.chain, name)
			}
		default:
			return invalid
		}
	}

	return nil
}

// call runs POST call.
func (h *Host) call(w http.ResponseWriter, r *http.Request, v *verified, body []byte) {
	if contentType := r.Header.Get("Content-Type"); contentType != "" && !strings.HasPrefix(strings.ToLower(contentType), "application/json") {
		h.write(w, v, refusal(http.StatusUnprocessableEntity, "invalid_arguments", "A Go host takes JSON calls; files aren't carried to Go hosts yet."))

		return
	}
	in, err := h.parse(body)
	if err != nil {
		h.write(w, v, err)

		return
	}
	if slices.Contains(in.chain, h.cfg.Name) {
		h.write(w, v, refusal(http.StatusLoopDetected, "peer_loop", fmt.Sprintf("This host (%s) is already waiting on this call: refused, a loop could deadlock.", h.cfg.Name)))

		return
	}
	now := h.cfg.Now()
	if !in.deadline.IsZero() && !in.deadline.After(now) {
		h.write(w, v, deadlineExceeded())

		return
	}
	if expected := r.Header.Get(HeaderSchema); expected != "" && !hmac.Equal([]byte(expected), []byte(h.digest)) {
		e := refusal(http.StatusConflict, "schema_mismatch", "The caller was generated from another schema; generate its client again.")
		e.details = map[string]string{"expected": expected, "actual": h.digest}
		h.write(w, v, e)

		return
	}
	method := h.services[in.service][in.method]
	if method == nil {
		h.write(w, v, refusal(http.StatusNotFound, "not_exposed", "The method is not exposed."))

		return
	}
	switch {
	case method.ActingAs == "required" && in.user == nil:
		h.write(w, v, refusal(http.StatusUnauthorized, "unauthenticated", "This method needs a user: send `acting_as`."))

		return
	case method.ActingAs == "none" && in.user != nil:
		h.write(w, v, refusal(http.StatusUnprocessableEntity, "invalid_acting_as", "This method takes no user."))

		return
	case method.Context == "tenant" && in.tenant == nil:
		h.write(w, v, refusal(http.StatusUnprocessableEntity, "invalid_context", "This method runs in the caller's tenant: send `tenant`."))

		return
	}
	if method.Context == "none" {
		in.tenant = nil
	}

	key, hasKey := r.Header[http.CanonicalHeaderKey(HeaderIdempotencyKey)]
	if !hasKey {
		h.run(w, r, v, method, in, now)

		return
	}
	if len(key) != 1 || !keyFormat.MatchString(key[0]) {
		h.write(w, v, refusal(http.StatusBadRequest, "bad_request", "Idempotency-Key must be 1 to 200 characters from A-Z, a-z, 0-9, `_`, `.`, `:` and `-`."))

		return
	}
	if method.Download {
		h.write(w, v, refusal(http.StatusUnprocessableEntity, "idempotency_unsupported", "A call whose result is a Download can't carry an Idempotency-Key."))

		return
	}
	scope := in.service + "\n" + in.method + "\n" + key[0]
	if in.user != nil {
		scope += "\nas:" + in.user.Guard + ":" + string(in.user.ID)
	}
	if in.tenant != nil {
		scope += "\ntenant:" + in.tenant.ID
	}
	status, answer, replayed, refused := h.idempotent(r.Context(), scope, in.fingerprint, func() (int, []byte) {
		recorder := &bufferedAnswer{header: http.Header{}}
		h.run(recorder, r, v, method, in, now)

		return recorder.status, recorder.body.Bytes()
	})
	if refused != nil {
		h.write(w, v, refused)

		return
	}
	if status == 0 {
		// The caller went away before the method ended: nothing to answer, nothing kept.
		return
	}
	headers := http.Header{}
	if replayed {
		headers.Set(HeaderReplayed, "true")
	}
	h.writeJSON(w, v, status, answer, headers)
}

// run runs a method with its deadline, in its own goroutine, and answers with its outcome: the
// result, the error it returned or the panic it raised, or deadline_exceeded when it didn't
// finish in time.
func (h *Host) run(w http.ResponseWriter, r *http.Request, v *verified, method *Method, in *incoming, now time.Time) {
	budget := method.Timeout
	if budget <= 0 {
		budget = h.cfg.Timeout
	}
	budget = min(budget, h.cfg.MaxTimeout)
	deadline := now.Add(budget)
	if !in.deadline.IsZero() && in.deadline.Before(deadline) {
		deadline = in.deadline
	}

	call := &Call{Service: in.service, Method: in.method, User: in.user, Tenant: in.tenant, args: in.args, used: map[string]bool{}}
	// A method that doesn't touch the database gets no app scope: its package runs without a
	// database, and any use of one panics (Laravel Go's db.From), which fails the call.
	base := context.Background()
	if method.DB != "none" {
		base = h.cfg.AppContext(base)
	}
	base = context.WithValue(base, callKey{}, &callScope{call: call, deadline: deadline, chain: append(slices.Clone(in.chain), h.cfg.Name)})
	ctx, cancel := context.WithDeadline(base, deadline)
	defer cancel()
	stop := context.AfterFunc(r.Context(), cancel)
	defer stop()

	type result struct {
		value any
		err   error
		panic any
		stack []byte
	}
	done := make(chan result, 1)
	go func() {
		defer func() {
			if p := recover(); p != nil {
				done <- result{panic: p, stack: debug.Stack()}
			}
		}()
		value, err := method.Run(ctx, call)
		done <- result{value: value, err: err}
	}()

	var out result
	select {
	case out = <-done:
	case <-ctx.Done():
		if r.Context().Err() != nil {
			return
		}
		h.write(w, v, deadlineExceeded())

		return
	}

	name := in.service + "." + in.method
	switch {
	case out.panic != nil:
		traceID := NewNonce()
		h.cfg.Logger.Error("bridge host: the package panicked", "trace_id", traceID, "call", name, "panic", fmt.Sprint(out.panic), "stack", string(out.stack))
		h.write(w, v, &hostError{status: http.StatusInternalServerError, code: "application_error", message: "The package call failed; see the host's log for this trace_id.", traceID: traceID})
	case out.err != nil:
		if refused, ok := out.err.(*hostError); ok {
			h.write(w, v, refused)

			return
		}
		e := classify(out.err, method.Errors)
		if e.code == "deadline_exceeded" || e.code == "application_error" && errors.Is(ctx.Err(), context.DeadlineExceeded) {
			h.write(w, v, deadlineExceeded())

			return
		}
		if e.log != "" {
			h.cfg.Logger.Error("bridge host: the package call failed", "trace_id", e.traceID, "call", name, "error", e.log)
		}
		h.write(w, v, e)
	case method.Download:
		download, ok := out.value.(Download)
		if !ok {
			h.write(w, v, refusal(http.StatusInternalServerError, "result_not_serializable", "The method's result is not a Download."))

			return
		}
		h.download(w, v, download)
	default:
		if _, ok := out.value.(Download); ok {
			h.write(w, v, refusal(http.StatusInternalServerError, "result_not_serializable", "The method returned a Download where its schema says a value."))

			return
		}
		h.ok(w, v, out.value)
	}
}

// ok answers {"ok": true, "result": value}.
func (h *Host) ok(w http.ResponseWriter, v *verified, value any) {
	body, err := marshal(map[string]any{"ok": true, "result": value})
	if err != nil {
		h.write(w, v, refusal(http.StatusInternalServerError, "result_not_serializable", "The method's result can't be written as JSON."))

		return
	}
	h.writeJSON(w, v, http.StatusOK, body, nil)
}

// write answers an error: {"ok": false, "error": ...}, signed when the request was verified.
func (h *Host) write(w http.ResponseWriter, v *verified, e *hostError) {
	body, err := marshal(map[string]any{"ok": false, "error": e.wire()})
	if err != nil {
		body = []byte(`{"ok":false,"error":{"code":"internal_error","message":"The host failed.","exception":null,"exception_chain":[],"trace_id":null,"details":null}}`)
	}
	h.writeJSON(w, v, e.status, body, nil)
}

func (h *Host) writeJSON(w http.ResponseWriter, v *verified, status int, body []byte, headers http.Header) {
	for name, values := range headers {
		w.Header()[name] = values
	}
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	if v != nil {
		w.Header().Set(HeaderSignature, v.key.Sign(ResponsePayload(v.nonce, status, body)))
	}
	w.WriteHeader(status)
	_, _ = w.Write(body)
}

// download answers a Download: its bytes, with X-Cognate-Bridge-Download and a signature over the
// nonce, the status, that header and the bytes' SHA-256.
func (h *Host) download(w http.ResponseWriter, v *verified, d Download) {
	meta := struct {
		Length int     `json:"length"`
		Name   *string `json:"name"`
		Type   *string `json:"type"`
	}{Length: len(d.Bytes)}
	if d.Name != "" {
		meta.Name = &d.Name
	}
	if d.Type != "" {
		meta.Type = &d.Type
	}
	header := EncodeHeader(mustMarshal(meta))
	w.Header().Set("Content-Type", "application/octet-stream")
	w.Header().Set("Content-Length", strconv.Itoa(len(d.Bytes)))
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set(HeaderDownload, header)
	w.Header().Set(HeaderSignature, v.key.Sign(DownloadPayload(v.nonce, http.StatusOK, header, SHA256Hex(d.Bytes))))
	w.WriteHeader(http.StatusOK)
	_, _ = w.Write(d.Bytes)
}

// bufferedAnswer keeps an answer to store it as an Idempotency-Key's outcome.
type bufferedAnswer struct {
	header http.Header
	status int
	body   bytes.Buffer
}

func (b *bufferedAnswer) Header() http.Header { return b.header }

func (b *bufferedAnswer) WriteHeader(status int) { b.status = status }

func (b *bufferedAnswer) Write(p []byte) (int, error) { return b.body.Write(p) }
