package bridge

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"net"
	"net/netip"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/brf-tech/cognate-laravel/go/internal/once"
	"go.laravel.com/config"
)

// Config holds the bridge's settings. [ConfigFrom] reads them from the same COGNATE_BRIDGE_*
// variables as Cognate's Rust client (Cognate docs/bridge.md, "Rust side"):
//
//	| Variable                              | Default    |
//	|---------------------------------------|------------|
//	| COGNATE_BRIDGE_URL                     | none       | unix:///path.sock or http://host:port[/base]
//	| COGNATE_BRIDGE_PREFIX                  | _cognate-bridge    | the PHP routes' prefix
//	| COGNATE_BRIDGE_HOST                    | localhost  | the Host header over a Unix socket
//	| COGNATE_BRIDGE_TIMEOUT                 | 10         | seconds per call
//	| COGNATE_BRIDGE_QUEUE_TIMEOUT           | 5          | seconds a call may wait for a slot
//	| COGNATE_BRIDGE_MAX_CONCURRENCY         | 8          | calls in flight at once
//	| COGNATE_BRIDGE_RETRIES                 | 2          | retries of idempotent calls
//	| COGNATE_BRIDGE_MAX_RESPONSE            | 16777216   | bytes of a call's answer
//	| COGNATE_BRIDGE_SESSION_COOKIE          | /health's  | the PHP app's session cookie
//	| COGNATE_BRIDGE_GUARD                   | PHP's      | the guard AuthUser asks about
//	| COGNATE_BRIDGE_POOL                    | true       | keep connections open (keep-alive)
//	| COGNATE_BRIDGE_POOL_IDLE_TIMEOUT       | 4          | seconds an idle connection stays open
//	| COGNATE_BRIDGE_FORWARD                 | none       | comma-separated forwarded prefixes
//	| COGNATE_BRIDGE_FORWARD_MAX_BODY        | 67108864   | bytes of a forwarded request's body
//	| COGNATE_BRIDGE_FORWARD_MAX_CONCURRENCY | 32         | forwarded requests in flight
type Config struct {
	// URL is where the PHP app listens: unix:///path.sock (or unix://./relative.sock), or
	// http://host:port with an optional base path. https:// is refused: the bridge stays on a
	// socket or a private network.
	URL string
	// Prefix is the PHP routes' prefix, without slashes.
	Prefix string
	// Host is the Host header of requests over a Unix socket.
	Host string
	// Timeout is how long one call may take, end to end; for a forwarded request, the time to
	// the answer's headers.
	Timeout time.Duration
	// QueueTimeout is how long a call may wait for one of MaxConcurrency's slots.
	QueueTimeout time.Duration
	// MaxConcurrency is how many calls may be in flight at once.
	MaxConcurrency int
	// Retries is how many times an idempotent call is repeated after a transient error.
	Retries int
	// MaxResponse is the largest call answer accepted, in bytes. Forwarded answers are
	// streamed and aren't held to it.
	MaxResponse int64
	// SessionCookie is the PHP app's session cookie name; read once from /health when empty.
	SessionCookie string
	// Guard is the guard AuthUser asks about; PHP's first allowed guard when empty.
	Guard string
	// Pool keeps connections to PHP open between calls (HTTP/1.1 keep-alive).
	Pool bool
	// PoolIdleTimeout is how long an idle pooled connection stays open. Keep it shorter than
	// the PHP server's keep-alive timeout.
	PoolIdleTimeout time.Duration
	// Forward lists the path prefixes the client may forward to PHP. A prefix matches itself
	// and the paths below it; one ending in $ matches only its exact path. Empty: nothing is
	// forwarded. [Config.Forwarding] adds to it. The PHP side has its own list
	// (cognate-bridge.forward.prefixes).
	Forward []string
	// ForwardRoutes lists the IDs of the PHP routes [Client.ForwardRoute] may forward to by name,
	// such as "POST posts". [Config.ForwardingRoutes] adds to it. The PHP side has its own list
	// (cognate-bridge.forward.routes).
	ForwardRoutes []string
	// ForwardGuard controls extra checks for HTTP requests sent to PHP.
	ForwardGuard ForwardGuard
	// ForwardMaxBody is the largest forwarded request body, in bytes.
	ForwardMaxBody int64
	// ForwardMaxConcurrency is how many forwarded requests may be in flight, bodies included.
	ForwardMaxConcurrency int
}

// DefaultConfig returns the defaults, with url as the PHP app's address.
func DefaultConfig(url string) Config {
	return Config{
		URL:                   url,
		Prefix:                "_cognate-bridge",
		Host:                  "localhost",
		Timeout:               10 * time.Second,
		QueueTimeout:          5 * time.Second,
		MaxConcurrency:        8,
		Retries:               2,
		MaxResponse:           16 << 20,
		Pool:                  true,
		PoolIdleTimeout:       once.IdleTimeout,
		ForwardMaxBody:        64 << 20,
		ForwardMaxConcurrency: 32,
	}
}

// ConfigFrom reads the COGNATE_BRIDGE_* variables from env (Laravel Go's process environment
// and .env reader), starting from the defaults. A value that doesn't parse keeps the default.
// The {livewire} forwarded prefix becomes Livewire's prefix for env's APP_KEY.
func ConfigFrom(env *config.Env) Config {
	cfg := DefaultConfig("")
	get := func(name string) (string, bool) {
		value, ok := env.Lookup(name)

		return strings.TrimSpace(value), ok && strings.TrimSpace(value) != ""
	}
	seconds := func(name string, into *time.Duration) {
		if value, ok := get(name); ok {
			if parsed, err := strconv.ParseFloat(value, 64); err == nil && parsed > 0 && parsed < 1e9 {
				*into = time.Duration(parsed * float64(time.Second))
			}
		}
	}
	positive := func(name string, into *int) {
		if value, ok := get(name); ok {
			if parsed, err := strconv.Atoi(value); err == nil && parsed > 0 {
				*into = parsed
			}
		}
	}
	size := func(name string, into *int64) {
		if value, ok := get(name); ok {
			if parsed, err := strconv.ParseInt(value, 10, 64); err == nil && parsed > 0 {
				*into = parsed
			}
		}
	}

	if value, ok := get("COGNATE_BRIDGE_URL"); ok {
		cfg.URL = value
	}
	if value, ok := get("COGNATE_BRIDGE_PREFIX"); ok {
		cfg.Prefix = strings.Trim(value, "/")
	}
	if value, ok := get("COGNATE_BRIDGE_HOST"); ok {
		cfg.Host = value
	}
	seconds("COGNATE_BRIDGE_TIMEOUT", &cfg.Timeout)
	seconds("COGNATE_BRIDGE_QUEUE_TIMEOUT", &cfg.QueueTimeout)
	positive("COGNATE_BRIDGE_MAX_CONCURRENCY", &cfg.MaxConcurrency)
	if value, ok := get("COGNATE_BRIDGE_RETRIES"); ok {
		if parsed, err := strconv.Atoi(value); err == nil && parsed >= 0 {
			cfg.Retries = parsed
		}
	}
	size("COGNATE_BRIDGE_MAX_RESPONSE", &cfg.MaxResponse)
	if value, ok := get("COGNATE_BRIDGE_SESSION_COOKIE"); ok {
		cfg.SessionCookie = value
	}
	if value, ok := get("COGNATE_BRIDGE_GUARD"); ok {
		cfg.Guard = value
	}
	if value, ok := get("COGNATE_BRIDGE_POOL"); ok {
		if parsed, err := strconv.ParseBool(value); err == nil {
			cfg.Pool = parsed
		}
	}
	seconds("COGNATE_BRIDGE_POOL_IDLE_TIMEOUT", &cfg.PoolIdleTimeout)
	if value, ok := get("COGNATE_BRIDGE_FORWARD"); ok {
		appKey, _ := env.Lookup("APP_KEY")
		cfg.Forward = ParsePrefixes(value, appKey)
	}
	cfg.ForwardGuard.ReadSettings(get)
	size("COGNATE_BRIDGE_FORWARD_MAX_BODY", &cfg.ForwardMaxBody)
	positive("COGNATE_BRIDGE_FORWARD_MAX_CONCURRENCY", &cfg.ForwardMaxConcurrency)

	return cfg
}

// LivewirePrefix is the forwarded prefix token for Livewire 4's endpoints, whose prefix
// Livewire derives from APP_KEY ("/livewire-" and the first 8 hex digits of
// sha256(APP_KEY . "livewire-endpoint")). Both sides of the bridge expand it with the running
// app's key.
const LivewirePrefix = "{livewire}"

// Livewire returns Livewire 4's endpoint prefix for an APP_KEY value.
func Livewire(appKey string) string {
	sum := sha256.Sum256([]byte(appKey + "livewire-endpoint"))

	return "/livewire-" + hex.EncodeToString(sum[:])[:8]
}

// livewireKey stands in a generated route's regex for the 8 hex digits Livewire computes from
// APP_KEY.
const livewireKey = "@livewire_key@"

// Keyed is a route's regex as the running app has it, for a path computed from APP_KEY.
func Keyed(regex, appKey string) string {
	return strings.ReplaceAll(regex, livewireKey, strings.TrimPrefix(Livewire(appKey), "/livewire-"))
}

// ParsePrefixes splits a comma-separated list of forwarded prefixes, such as
// "/admin, /livewire/", into "/admin" and "/livewire". Each starts with "/", has no trailing
// "/" (except "/" itself) and no "." or ".." segment; an entry with one, or with a brace other
// than the {livewire} token, is dropped. A "$" at the end makes the entry one exact path.
func ParsePrefixes(list, appKey string) []string {
	var prefixes []string
	for entry := range strings.SplitSeq(list, ",") {
		entry = strings.TrimSpace(entry)
		if entry == "" {
			continue
		}
		if entry == LivewirePrefix {
			entry = Livewire(appKey)
		}
		exact := strings.HasSuffix(entry, "$")
		entry = strings.TrimSuffix(entry, "$")
		prefix := "/" + strings.Trim(entry, "/")
		if strings.ContainsAny(prefix, "{}$ ?#") || hasDotSegment(prefix) {
			continue
		}
		if exact {
			prefix += "$"
		}
		prefixes = append(prefixes, prefix)
	}

	return prefixes
}

// Forwarding returns c with prefixes added to Forward, each read as COGNATE_BRIDGE_FORWARD's are
// ([ParsePrefixes]). A generated app adds the prefixes of the routes it leaves to PHP, so they are
// forwarded with or without the variable.
func (c Config) Forwarding(appKey string, prefixes ...string) Config {
	c.Forward = slices.Concat(c.Forward, ParsePrefixes(strings.Join(prefixes, ","), appKey))

	return c
}

// ForwardingRoutes returns c with the IDs of PHP routes added to ForwardRoutes. A generated app
// adds the routes it left to PHP.
func (c Config) ForwardingRoutes(ids ...string) Config {
	c.ForwardRoutes = slices.Concat(c.ForwardRoutes, ids)

	return c
}

// ForwardingPolicy returns c with the permission list a generated app was built with
// (cognate/forward-guard.json). COGNATE_BRIDGE_FORWARD_POLICY names a file to use instead.
func (c Config) ForwardingPolicy(json string) Config {
	c.ForwardGuard.Embedded = json

	return c
}

// Forwards reports whether path is under one of c.Forward's prefixes: a prefix matches itself
// and the paths below it ("/admin" matches "/admin" and "/admin/users", never
// "/administrator"), "/" matches every path, and one ending in "$" only its exact path.
func (c Config) Forwards(path string) bool {
	return c.forwardPrefixFor(path) != ""
}

func (c Config) forwardPrefixFor(path string) string {
	for _, prefix := range c.Forward {
		if exact, ok := strings.CutSuffix(prefix, "$"); ok {
			if path == exact {
				return prefix
			}

			continue
		}
		if prefix == "/" || path == prefix {
			return prefix
		}
		if rest, ok := strings.CutPrefix(path, prefix); ok && strings.HasPrefix(rest, "/") {
			return prefix
		}
	}

	return ""
}

// An endpoint is where the PHP app listens.
type endpoint struct {
	// socket is a Unix socket's path; empty for TCP.
	socket string
	// address is TCP's host:port.
	address string
	// host is the Host header.
	host string
	// base is TCP's base path, without a trailing slash.
	base string
}

func parseEndpoint(url, unixHost string) (endpoint, error) {
	if path, ok := strings.CutPrefix(url, "unix://"); ok {
		if !strings.HasPrefix(path, "/") && !strings.HasPrefix(path, ".") {
			return endpoint{}, &ConfigError{Reason: fmt.Sprintf("%q: write a Unix socket as unix:///absolute/path.sock or unix://./relative.sock", url)}
		}

		return endpoint{socket: path, host: unixHost}, nil
	}
	if strings.HasPrefix(url, "https://") {
		return endpoint{}, &ConfigError{Reason: "the bridge speaks plain HTTP over a Unix socket or a private network; https:// isn't supported"}
	}
	rest, ok := strings.CutPrefix(url, "http://")
	if !ok {
		if url == "" {
			return endpoint{}, &ConfigError{Reason: "COGNATE_BRIDGE_URL is not set"}
		}

		return endpoint{}, &ConfigError{Reason: fmt.Sprintf("%q is neither unix:///path.sock nor http://host:port", url)}
	}
	authority, base := rest, ""
	if slash := strings.IndexByte(rest, '/'); slash >= 0 {
		authority, base = rest[:slash], rest[slash:]
	}

	host, port := authority, "80"
	if bracketed, ok := strings.CutPrefix(authority, "["); ok {
		address, after, closed := strings.Cut(bracketed, "]")
		if !closed {
			return endpoint{}, &ConfigError{Reason: fmt.Sprintf("%q has an unclosed IPv6 address", url)}
		}
		if _, err := netip.ParseAddr(address); err != nil {
			return endpoint{}, &ConfigError{Reason: fmt.Sprintf("%q has an invalid IPv6 address", url)}
		}
		host = address
		if after != "" {
			p, ok := strings.CutPrefix(after, ":")
			if !ok {
				return endpoint{}, &ConfigError{Reason: fmt.Sprintf("%q has an invalid port", url)}
			}
			port = p
		}
	} else if h, p, found := strings.Cut(authority, ":"); found {
		host, port = h, p
	}
	if host == "" {
		return endpoint{}, &ConfigError{Reason: fmt.Sprintf("%q has no host", url)}
	}
	number, err := strconv.ParseUint(port, 10, 16)
	if err != nil || number == 0 {
		return endpoint{}, &ConfigError{Reason: fmt.Sprintf("%q has an invalid port", url)}
	}

	header := host
	if strings.Contains(host, ":") {
		header = "[" + host + "]"
	}
	if number != 80 {
		header += ":" + port
	}

	return endpoint{
		address: net.JoinHostPort(host, port),
		host:    header,
		base:    strings.TrimRight(base, "/"),
	}, nil
}
