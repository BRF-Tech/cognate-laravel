package bridge

import (
	"context"
	"encoding/json"
	"fmt"
	"maps"
	"net/http"
	"slices"
	"time"
)

// CallOptions are how to make one call. The zero value is a guest call outside any context,
// not repeated after a failure.
type CallOptions struct {
	// Idempotent marks the method as safe to repeat (#[Expose(idempotent: true)]), so the
	// client retries it after a transport error, a timeout or a 503.
	Idempotent bool
	// IdempotencyKey is sent as Idempotency-Key: PHP runs the call once per key and answers
	// repeats with the first outcome, so the client may retry it too.
	IdempotencyKey string
	// Schema is the schema digest the caller was written against, sent as X-Cognate-Bridge-Schema.
	// PHP answers 409 schema_mismatch when its schema differs.
	Schema string
	// Timeout overrides the client's timeout for each attempt of this call.
	Timeout time.Duration
	// Context names the PHP contexts the call runs in, such as {"tenant": "acme"}. Sent in the
	// signed body, with the contexts of [InContext] that it doesn't name.
	Context map[string]string
	// ActingAs is the PHP user the call runs as (PHP sets it on the guard for the call only).
	// Nil: a guest.
	ActingAs *ActingAs
}

// ActingAs names the PHP user a call runs as: the user's key on a guard (PHP's first allowed
// guard when Guard is empty).
type ActingAs struct {
	Guard string          `json:"guard,omitempty"`
	ID    json.RawMessage `json:"id"`
}

// As returns the ActingAs of the user PHP found for the browser's session ([Client.AuthUser]),
// never one a client named.
func As(user *PhpUser) *ActingAs {
	return &ActingAs{ID: user.RawID}
}

// AsID returns the ActingAs of the user with key id (a number or a string) on guard.
func AsID(guard string, id any) *ActingAs {
	raw, err := marshal(id)
	if err != nil {
		raw = []byte("null")
	}

	return &ActingAs{Guard: guard, ID: raw}
}

// A ModelRef is how a model crosses the bridge: {"type": morph alias, "id": key}.
type ModelRef struct {
	Type string `json:"type"`
	ID   any    `json:"id"`
}

// Model returns the reference to the model with this morph alias and key.
func Model(alias string, id any) ModelRef {
	return ModelRef{Type: alias, ID: id}
}

type callBody struct {
	Service  string            `json:"service"`
	Method   string            `json:"method"`
	Args     json.RawMessage   `json:"args"`
	Context  map[string]string `json:"context,omitempty"`
	ActingAs *ActingAs         `json:"acting_as,omitempty"`
	Scope    *wireScope        `json:"scope,omitempty"`
}

// wireScope is a call's signed scope (Cognate docs/bridge-peers.md, "Call chains"): its absolute
// deadline in Unix milliseconds, and the apps already waiting on it, outermost first.
type wireScope struct {
	Deadline int64    `json:"deadline,omitempty"`
	Chain    []string `json:"chain"`
}

// phpName is the PHP app's name in call chains.
const phpName = "php"

// scopeFor is the scope a call made inside a host call carries on (nil outside one), or a
// *LoopError when the PHP app is already waiting on that call.
func scopeFor(ctx context.Context) (*wireScope, error) {
	chain := ChainFrom(ctx)
	if chain == nil {
		return nil, nil
	}
	if slices.Contains(chain, phpName) {
		return nil, &LoopError{Target: phpName, Chain: chain}
	}
	scope := &wireScope{Chain: chain}
	if deadline, ok := ctx.Deadline(); ok {
		scope.Deadline = deadline.UnixMilli()
	}

	return scope, nil
}

// Call calls an exposed PHP method (POST call) and returns its JSON result. args is the
// method's arguments by name, as an object: a map, a struct, or JSON text
// ([json.RawMessage]); nil sends {}. An adapter call (adapter_call) is a call of the adapter's
// service and method.
func (c *Client) Call(ctx context.Context, service, method string, args any, options *CallOptions) (json.RawMessage, error) {
	result, err := c.call(ctx, service, method, args, options)

	return result.result, err
}

// CallAs calls an exposed PHP method like [Client.Call] and decodes its result into T.
func (c *Client) CallAs[T any](ctx context.Context, service, method string, args any, options *CallOptions) (T, error) {
	var value T
	result, err := c.Call(ctx, service, method, args, options)
	if err != nil {
		return value, err
	}
	if err := json.Unmarshal(result, &value); err != nil {
		return value, &InvalidResponseError{Reason: fmt.Sprintf("the result of %s.%s isn't a %T: %v", service, method, value, err)}
	}

	return value, nil
}

// Replayed calls like [Client.Call] and also reports whether PHP answered with an
// Idempotency-Key's first outcome (Idempotent-Replayed: true).
func (c *Client) Replayed(ctx context.Context, service, method string, args any, options *CallOptions) (json.RawMessage, bool, error) {
	result, err := c.call(ctx, service, method, args, options)

	return result.result, result.replayed, err
}

func (c *Client) call(ctx context.Context, service, method string, args any, options *CallOptions) (answer, error) {
	if options == nil {
		options = &CallOptions{}
	}
	encoded := json.RawMessage("{}")
	switch args := args.(type) {
	case nil:
	case json.RawMessage:
		encoded = args
	default:
		raw, err := marshal(args)
		if err != nil {
			return answer{}, &ConfigError{Reason: "couldn't encode the arguments: " + err.Error()}
		}
		encoded = raw
	}

	scope, err := scopeFor(ctx)
	if err != nil {
		return answer{}, err
	}
	contexts := ContextsOf(ctx)
	maps.Copy(contexts, options.Context)
	body, err := marshal(callBody{Service: service, Method: method, Args: encoded, Context: contexts, ActingAs: options.ActingAs, Scope: scope})
	if err != nil {
		return answer{}, &ConfigError{Reason: "couldn't encode the call: " + err.Error()}
	}
	headers := http.Header{}
	if options.Schema != "" {
		headers.Set(HeaderSchema, options.Schema)
	}
	if options.IdempotencyKey != "" {
		headers.Set(HeaderIdempotencyKey, options.IdempotencyKey)
	}

	return c.exchange(ctx, outgoing{
		method:   http.MethodPost,
		endpoint: "call",
		body:     body,
		headers:  headers,
		timeout:  options.Timeout,
		retry:    options.Idempotent || options.IdempotencyKey != "",
	})
}

// Health is what GET health reports.
type Health struct {
	Protocol         string `json:"protocol"`
	Package          string `json:"package"`
	PHP              string `json:"php"`
	Laravel          string `json:"laravel"`
	SAPI             string `json:"sapi"`
	SchemaDigest     string `json:"schema_digest"`
	MaxExecutionTime int    `json:"max_execution_time"`
	SessionCookie    string `json:"session_cookie"`
}

// Health reads the PHP side's health (GET health): its protocol, versions, schema digest,
// max_execution_time and session cookie name.
func (c *Client) Health(ctx context.Context) (*Health, error) {
	result, err := c.exchange(ctx, outgoing{method: http.MethodGet, endpoint: "health", retry: true})
	if err != nil {
		return nil, err
	}
	var health Health
	if err := json.Unmarshal(result.result, &health); err != nil {
		return nil, &InvalidResponseError{Reason: "the health answer isn't valid: " + err.Error()}
	}
	if health.SessionCookie != "" {
		c.mu.Lock()
		c.sessionCookie = health.SessionCookie
		c.mu.Unlock()
	}

	return &health, nil
}

// Schema returns the PHP app's bridge schema document (GET schema).
func (c *Client) Schema(ctx context.Context) (json.RawMessage, error) {
	result, err := c.exchange(ctx, outgoing{method: http.MethodGet, endpoint: "schema", retry: true})

	return result.result, err
}

// Expect is what [Client.Check] requires of the PHP side.
type Expect struct {
	// SchemaDigest is the digest the app's calls were written against; empty skips the check.
	SchemaDigest string
	// SessionCookie is the app's own session cookie name, which must differ from PHP's.
	SessionCookie string
}

// Check reads the PHP side's health and fails when it speaks another protocol, its schema
// digest isn't the expected one, the client's timeout isn't shorter than PHP's
// max_execution_time, or both apps use the same session cookie name: the checks Cognate's
// service provider makes when the app boots.
func (c *Client) Check(ctx context.Context, expect Expect) (*Health, error) {
	health, err := c.Health(ctx)
	if err != nil {
		return nil, err
	}
	switch {
	case health.Protocol != Protocol:
		return health, &ConfigError{Reason: fmt.Sprintf("the PHP side speaks %q, not %s", health.Protocol, Protocol)}
	case expect.SchemaDigest != "" && health.SchemaDigest != expect.SchemaDigest:
		return health, &ConfigError{Reason: fmt.Sprintf("the PHP app's bridge schema is %s, not %s", health.SchemaDigest, expect.SchemaDigest)}
	case health.MaxExecutionTime > 0 && c.cfg.Timeout >= time.Duration(health.MaxExecutionTime)*time.Second:
		return health, &ConfigError{Reason: fmt.Sprintf("COGNATE_BRIDGE_TIMEOUT (%s) must be shorter than PHP's max_execution_time (%ds)", c.cfg.Timeout, health.MaxExecutionTime)}
	case expect.SessionCookie != "" && expect.SessionCookie == health.SessionCookie:
		return health, &ConfigError{Reason: fmt.Sprintf("both apps use the session cookie %q: give the Go app another SESSION_COOKIE", health.SessionCookie)}
	}

	return health, nil
}

// PhpContext is a PHP context, such as a tenant, that PHP resolved: its name, its ID, and
// what PHP describes of it (never credentials).
type PhpContext struct {
	Name string                     `json:"name"`
	ID   string                     `json:"id"`
	Data map[string]json.RawMessage `json:"data"`
}

// ResolveContext asks PHP which context value names (POST context/resolve), such as the
// tenant of a domain: client.ResolveContext(ctx, "tenant", "domain", host). It returns nil
// when there is none.
func (c *Client) ResolveContext(ctx context.Context, name, by, value string) (*PhpContext, error) {
	body, err := marshal(map[string]string{"context": name, "by": by, "value": value})
	if err != nil {
		return nil, &ConfigError{Reason: err.Error()}
	}
	result, err := c.exchange(ctx, outgoing{method: http.MethodPost, endpoint: "context/resolve", body: body, retry: true})
	if err != nil {
		return nil, err
	}
	var decoded struct {
		Context *PhpContext `json:"context"`
	}
	if err := json.Unmarshal(result.result, &decoded); err != nil {
		return nil, &InvalidResponseError{Reason: "the context answer isn't valid: " + err.Error()}
	}

	return decoded.Context, nil
}

type contextsKey struct{}

// InContext returns ctx running in the PHP contexts given: every call and forward made with it
// names them in its signed body or envelope, unless it names the same context itself.
func InContext(ctx context.Context, contexts ...*PhpContext) context.Context {
	merged := ContextsOf(ctx)
	for _, pc := range contexts {
		if pc != nil {
			merged[pc.Name] = pc.ID
		}
	}

	return context.WithValue(ctx, contextsKey{}, merged)
}

// WithoutContext returns ctx outside the PHP context name: bridge calls made with it leave that one
// out.
func WithoutContext(ctx context.Context, name string) context.Context {
	contexts := ContextsOf(ctx)
	delete(contexts, name)

	return context.WithValue(ctx, contextsKey{}, contexts)
}

// ContextsOf returns a copy of the PHP contexts ctx runs in, by name, never nil.
func ContextsOf(ctx context.Context) map[string]string {
	contexts := map[string]string{}
	if current, ok := ctx.Value(contextsKey{}).(map[string]string); ok {
		maps.Copy(contexts, current)
	}

	return contexts
}
