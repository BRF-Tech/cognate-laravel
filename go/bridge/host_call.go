package bridge

import (
	"context"
	"encoding/json"
	"fmt"
	"math"
	"net/http"
	"slices"
	"strings"
	"time"
)

// A Call is one call a [Host] runs: what an adapter reads its arguments, user and tenant from.
// Generated adapters read each argument with [Arg] or [ArgOr], then call [Call.Done], which
// refuses unknown, missing and mistyped arguments (422 invalid_arguments) before the package
// runs.
type Call struct {
	// Service and Method name the call.
	Service, Method string
	// User is the acting user the caller named, or nil.
	User *PeerUser
	// Tenant is the caller's tenant, or nil.
	Tenant *PeerTenant

	args map[string]json.RawMessage
	used map[string]bool
	err  *hostError
}

// A PeerUser is the user a call runs as, as the caller resolved it from PHP: the guard, the key
// and the attributes PHP shares (cognate-bridge.auth.attributes, never $hidden ones).
type PeerUser struct {
	Guard      string
	ID         json.RawMessage
	Attributes map[string]any
}

// IDString is the user's key as text: a string key, or an integer key's digits.
func (u *PeerUser) IDString() string {
	var text string
	if json.Unmarshal(u.ID, &text) == nil {
		return text
	}

	return string(u.ID)
}

// A PeerTenant is the tenant a call runs in: its ID and what PHP describes of it (never
// credentials).
type PeerTenant struct {
	ID   string
	Data map[string]any
}

type callKey struct{}

// callScope is what a host call puts in its context: the call (user, tenant) and the scope a
// nested call carries on.
type callScope struct {
	call     *Call
	deadline time.Time
	chain    []string
}

// UserFrom returns the user the host call running in ctx acts as, or nil.
func UserFrom(ctx context.Context) *PeerUser {
	if scope, ok := ctx.Value(callKey{}).(*callScope); ok {
		return scope.call.User
	}

	return nil
}

// TenantFrom returns the tenant the host call running in ctx runs in, or nil.
func TenantFrom(ctx context.Context) *PeerTenant {
	if scope, ok := ctx.Value(callKey{}).(*callScope); ok {
		return scope.call.Tenant
	}

	return nil
}

// ChainFrom returns the apps waiting on the host call running in ctx, outermost first, this
// host last: what a call made from inside it carries as scope.chain. Nil outside a host call.
func ChainFrom(ctx context.Context) []string {
	if scope, ok := ctx.Value(callKey{}).(*callScope); ok {
		return slices.Clone(scope.chain)
	}

	return nil
}

func (c *Call) fail(name, reason string) {
	if c.err == nil {
		c.err = refusal(http.StatusUnprocessableEntity, "invalid_arguments", fmt.Sprintf("args.%s: %s.", name, reason))
	}
}

// Done reports the first argument problem: an unknown argument, a missing one or one of the
// wrong type, as 422 invalid_arguments. Generated adapters call it after reading every
// argument and before calling the package.
func (c *Call) Done() error {
	if c.err == nil {
		names := make([]string, 0, len(c.args))
		for name := range c.args {
			names = append(names, name)
		}
		slices.Sort(names)
		for _, name := range names {
			if !c.used[name] {
				c.fail(name, "unknown argument")
			}
		}
	}
	if c.err != nil {
		return c.err
	}

	return nil
}

// UserID is the acting user's key as text, for a {"user": "id"} argument. A call without a user
// is refused before the adapter runs when its method requires one.
func (c *Call) UserID() string {
	if c.User == nil {
		if c.err == nil {
			c.err = refusal(http.StatusUnauthorized, "unauthenticated", "This method needs a user: send `acting_as`.")
		}

		return ""
	}

	return c.User.IDString()
}

// UserAttribute is one of the acting user's attributes as text, for a
// {"user": "attributes.<name>"} argument: a string as it is, a number or a boolean as JSON.
// A missing or null attribute refuses the call (422 invalid_acting_as).
func (c *Call) UserAttribute(name string) string {
	if c.User == nil {
		if c.err == nil {
			c.err = refusal(http.StatusUnauthorized, "unauthenticated", "This method needs a user: send `acting_as`.")
		}

		return ""
	}
	switch value := c.User.Attributes[name].(type) {
	case string:
		return value
	case json.Number:
		return value.String()
	case bool:
		return fmt.Sprint(value)
	}
	if c.err == nil {
		c.err = refusal(http.StatusUnprocessableEntity, "invalid_acting_as", fmt.Sprintf("acting_as.attributes.%s: the user has no such attribute; list it in cognate-bridge.auth.attributes.", name))
	}

	return ""
}

// TenantID is the caller's tenant ID, for a {"tenant": "id"} argument.
func (c *Call) TenantID() string {
	if c.Tenant == nil {
		if c.err == nil {
			c.err = refusal(http.StatusUnprocessableEntity, "invalid_context", "This method runs in the caller's tenant: send `tenant`.")
		}

		return ""
	}

	return c.Tenant.ID
}

// Arg reads the required argument name as T, strictly: int64 takes a JSON integer only,
// float64 any number, string a string, bool a boolean; a pointer takes null too; slices take
// arrays and maps objects of those scalars. A wrong or missing argument is recorded for
// [Call.Done] and the zero value returned.
func Arg[T any](c *Call, name string) T {
	var value T
	c.used[name] = true
	raw, ok := c.args[name]
	if !ok {
		c.fail(name, "missing")

		return value
	}
	if err := decodeArg(raw, &value); err != "" {
		c.fail(name, err)
	}

	return value
}

// ArgOr reads the optional argument name as T like [Arg], or returns fallback when the call
// leaves it out.
func ArgOr[T any](c *Call, name string, fallback T) T {
	c.used[name] = true
	if _, ok := c.args[name]; !ok {
		return fallback
	}

	return Arg[T](c, name)
}

// decodeArg decodes raw into *target, strictly; it returns why it can't, or "".
func decodeArg(raw json.RawMessage, target any) string {
	value, err := decodeJSON(raw)
	if err != nil {
		return "not valid JSON"
	}
	switch target := target.(type) {
	case *int64:
		return scalarInt(value, target)
	case *float64:
		return scalarFloat(value, target)
	case *string:
		return scalarString(value, target)
	case *bool:
		return scalarBool(value, target)
	case **int64:
		return nullable(value, target, scalarInt)
	case **float64:
		return nullable(value, target, scalarFloat)
	case **string:
		return nullable(value, target, scalarString)
	case **bool:
		return nullable(value, target, scalarBool)
	case *[]int64:
		return list(value, target, scalarInt)
	case *[]float64:
		return list(value, target, scalarFloat)
	case *[]string:
		return list(value, target, scalarString)
	case *[]bool:
		return list(value, target, scalarBool)
	case *map[string]int64:
		return dict(value, target, scalarInt)
	case *map[string]float64:
		return dict(value, target, scalarFloat)
	case *map[string]string:
		return dict(value, target, scalarString)
	case *map[string]bool:
		return dict(value, target, scalarBool)
	case **[]int64:
		return nullable(value, target, func(v any, t *[]int64) string { return list(v, t, scalarInt) })
	case **[]float64:
		return nullable(value, target, func(v any, t *[]float64) string { return list(v, t, scalarFloat) })
	case **[]string:
		return nullable(value, target, func(v any, t *[]string) string { return list(v, t, scalarString) })
	case **[]bool:
		return nullable(value, target, func(v any, t *[]bool) string { return list(v, t, scalarBool) })
	case **map[string]int64:
		return nullable(value, target, func(v any, t *map[string]int64) string { return dict(v, t, scalarInt) })
	case **map[string]float64:
		return nullable(value, target, func(v any, t *map[string]float64) string { return dict(v, t, scalarFloat) })
	case **map[string]string:
		return nullable(value, target, func(v any, t *map[string]string) string { return dict(v, t, scalarString) })
	case **map[string]bool:
		return nullable(value, target, func(v any, t *map[string]bool) string { return dict(v, t, scalarBool) })
	}

	return fmt.Sprintf("the adapter reads it as %T, which the bridge doesn't carry", target)
}

func scalarInt(value any, target *int64) string {
	number, ok := value.(json.Number)
	if !ok || strings.ContainsAny(number.String(), ".eE") {
		return "expected an integer"
	}
	parsed, err := number.Int64()
	if err != nil {
		return "expected an integer within 64 bits"
	}
	*target = parsed

	return ""
}

func scalarFloat(value any, target *float64) string {
	number, ok := value.(json.Number)
	if !ok {
		return "expected a number"
	}
	parsed, err := number.Float64()
	if err != nil || math.IsInf(parsed, 0) {
		return "expected a finite number"
	}
	*target = parsed

	return ""
}

func scalarString(value any, target *string) string {
	text, ok := value.(string)
	if !ok {
		return "expected a string"
	}
	*target = text

	return ""
}

func scalarBool(value any, target *bool) string {
	flag, ok := value.(bool)
	if !ok {
		return "expected a boolean"
	}
	*target = flag

	return ""
}

func nullable[T any](value any, target **T, read func(any, *T) string) string {
	if value == nil {
		*target = nil

		return ""
	}
	var inner T
	if err := read(value, &inner); err != "" {
		return err + " or null"
	}
	*target = &inner

	return ""
}

func list[T any](value any, target *[]T, read func(any, *T) string) string {
	items, ok := value.([]any)
	if !ok {
		return "expected a list"
	}
	out := make([]T, len(items))
	for i, item := range items {
		if err := read(item, &out[i]); err != "" {
			return fmt.Sprintf("item %d: %s", i, err)
		}
	}
	*target = out

	return ""
}

func dict[T any](value any, target *map[string]T, read func(any, *T) string) string {
	entries, ok := value.(map[string]any)
	if !ok {
		return "expected an object"
	}
	out := make(map[string]T, len(entries))
	for key, item := range entries {
		var decoded T
		if err := read(item, &decoded); err != "" {
			return fmt.Sprintf("%s: %s", key, err)
		}
		out[key] = decoded
	}
	*target = out

	return ""
}

// Ptr returns a pointer to v: generated adapters pass a nullable parameter's default with it.
func Ptr[T any](v T) *T {
	return &v
}

// A Download is a file a hosted method returns: its bytes, signed with their name, type and
// length (as a PHP Download is).
type Download struct {
	// Name is the file name; empty: none.
	Name string
	// Type is the media type; empty: none.
	Type string
	// Bytes are the file's content.
	Bytes []byte
}
