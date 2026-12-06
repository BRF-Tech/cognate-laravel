package connector

import (
	"fmt"
	"net/http"
	"regexp"
	"slices"
	"strings"
	"unicode/utf8"

	"github.com/brf-tech/phgo/go/bridge"
)

// The reasons PHP gets a request without a route of its own being matched for it (the envelope's
// fallback).
const (
	// FallbackUnmatched: no route matches; PHP answers 404 or 405 itself.
	FallbackUnmatched = "unmatched"
	// FallbackApprox: the match is doubtful (an approximate route, a method override that can't
	// be read exactly, a path PHP may read differently); PHP answers by its own router.
	FallbackApprox = "approx"
	// FallbackPrefix: the path is under a package prefix.
	FallbackPrefix = "prefix"
	// FallbackReroute: the owner answered that this request is PHP's (pending flash).
	FallbackReroute = "reroute:flash_pending"
)

// Decision is where a request goes.
type Decision struct {
	// Owner is the app that answers.
	Owner string
	// Route is the matched route's ID, when the owner's route is known for certain.
	Route string
	// Fallback is why PHP gets the request without a route of its own (Owner is php).
	Fallback string
	// Session is whether the matched route starts a session.
	Session bool
	// Why explains a fallback, for the log.
	Why string
}

// Matcher matches requests the way Laravel's router does, on a table's routes.
type Matcher struct {
	table    *Table
	routes   []matcherRoute
	byMethod map[string][]int
	methods  []string
	prefixes []string
	// The method override's limits (MatcherOptions).
	maxBody      int64
	maxInputVars int
}

type matcherRoute struct {
	*Route
	path *regexp.Regexp
	host *regexp.Regexp
}

// MatcherOptions are the matcher's limits.
type MatcherOptions struct {
	// AppKey expands the {livewire} prefix.
	AppKey string
	// MaxOverrideBody is the most of a POST's body read to find its _method.
	MaxOverrideBody int64
	// MaxInputVars is PHP's max_input_vars: a body with as many fields is doubtful.
	MaxInputVars int
}

// NewMatcher compiles a table's regexes. A regex that doesn't compile refuses the table.
func NewMatcher(table *Table, options MatcherOptions) (*Matcher, error) {
	m := &Matcher{
		table:        table,
		byMethod:     map[string][]int{},
		maxBody:      options.MaxOverrideBody,
		maxInputVars: options.MaxInputVars,
	}
	if m.maxInputVars <= 0 {
		m.maxInputVars = 1000
	}
	for i := range table.Routes {
		r := &table.Routes[i]
		path, err := regexp.Compile(r.Regex)
		if err != nil {
			return nil, &TableError{Reason: fmt.Sprintf("the route %q's regex doesn't compile: %v", r.ID, err)}
		}
		route := matcherRoute{Route: r, path: path}
		if r.HostRegex != nil {
			host, err := regexp.Compile(*r.HostRegex)
			if err != nil {
				return nil, &TableError{Reason: fmt.Sprintf("the route %q's host regex doesn't compile: %v", r.ID, err)}
			}
			route.host = host
		}
		m.routes = append(m.routes, route)
		for _, method := range r.Methods {
			m.byMethod[method] = append(m.byMethod[method], len(m.routes)-1)
			if !slices.Contains(m.methods, method) {
				m.methods = append(m.methods, method)
			}
		}
	}
	for _, p := range table.Prefixes {
		prefix := p.Prefix
		if prefix == bridge.LivewirePrefix {
			prefix = bridge.Livewire(options.AppKey)
		}
		m.prefixes = append(m.prefixes, prefix)
	}

	return m, nil
}

// Request is what the matcher reads of a request.
type Request struct {
	// Method is the method on the request line.
	Method string
	// Target is the request target: the path and query as the client sent them.
	Target string
	// Host is the client's host, with a port when it isn't the scheme's default.
	Host string
	// Secure is whether the client used HTTPS.
	Secure bool
	// Header is the client's headers.
	Header http.Header
	// Body gives the body's first bytes, for a POST's method override.
	Body Peeker
}

// Peeker reads up to n bytes of a body without consuming it: the bytes, and whether they are the
// whole body.
type Peeker interface {
	Peek(n int64) ([]byte, bool, error)
}

func php(fallback, why string) Decision {
	return Decision{Owner: PHP, Fallback: fallback, Why: why}
}

// Decide matches a request: Laravel's route for the method PHP's router would use, or PHP with a
// fallback reason when nothing matches or the match isn't certain.
func (m *Matcher) Decide(in Request) Decision {
	rawPath, query, _ := strings.Cut(in.Target, "?")
	if strings.Contains(in.Target, "#") {
		return php(FallbackApprox, "a # in the request target (PHP cuts it off)")
	}
	if !strings.HasPrefix(rawPath, "/") || strings.HasPrefix(rawPath, "//") {
		return php(FallbackApprox, "a path that doesn't start with a single /")
	}
	decoded := bridge.RawURLDecode(rawPath)
	for _, prefix := range m.prefixes {
		if under(decoded, prefix) {
			return php(FallbackPrefix, "under "+prefix)
		}
	}
	// UriValidator: rtrim($request->getPathInfo(), '/') ?: '/', then rawurldecode().
	trimmed := strings.TrimRight(rawPath, "/")
	if trimmed == "" {
		trimmed = "/"
	}
	path := bridge.RawURLDecode(trimmed)
	if !utf8.ValidString(path) {
		return php(FallbackUnmatched, "the path isn't valid UTF-8 (PHP's routes match none)")
	}
	if first, _, _ := strings.Cut(strings.TrimPrefix(path, "/"), "/"); first == "index.php" {
		return php(FallbackApprox, "a path under the front controller (index.php)")
	}
	host := routingHost(in.Host)

	method := asciiUpper(in.Method)
	if method != in.Method {
		return php(FallbackApprox, "a method not in uppercase (PHP uppercases it; an upstream may not)")
	}
	if method == http.MethodPost {
		effective, doubt := m.override(in, query, path, host)
		if doubt != "" {
			return php(FallbackApprox, doubt)
		}
		method = effective
	}

	route := m.first(method, path, host, in.Secure)
	switch {
	case route == nil:
		return php(FallbackUnmatched, "no route")
	case route.Approx:
		return php(FallbackApprox, "the approximate route "+route.ID)
	default:
		return Decision{Owner: route.Owner, Route: route.ID, Session: route.Session}
	}
}

// first is Laravel's matchAgainstRoutes for one method: the first route, in router order, whose
// path, scheme and host match (fallback routes are last in the table).
func (m *Matcher) first(method, path, host string, secure bool) *matcherRoute {
	for _, i := range m.byMethod[method] {
		r := &m.routes[i]
		if !r.path.MatchString(path) {
			continue
		}
		if r.Scheme != nil && (*r.Scheme == "https") != secure {
			continue
		}
		if r.host != nil && !r.host.MatchString(host) {
			continue
		}

		return r
	}

	return nil
}

// owner is who answers a method: the route's owner, or PHP when nothing or an approximate route
// matches.
func (m *Matcher) owner(method, path, host string, secure bool) string {
	route := m.first(method, path, host, secure)
	if route == nil || route.Approx {
		return PHP
	}

	return route.Owner
}

// phpEitherWay reports whether every method a POST could be overridden to goes to PHP: then its
// body needn't be read.
func (m *Matcher) phpEitherWay(path, host string, secure bool) bool {
	if m.owner(http.MethodPost, path, host, secure) != PHP {
		return false
	}
	for _, method := range m.methods {
		if m.owner(method, path, host, secure) != PHP {
			return false
		}
	}

	return true
}

// routingHost is Symfony's getHost(): the host without a final ":<digits>", lowercased.
func routingHost(host string) string {
	host = strings.TrimSpace(host)
	if i := strings.LastIndexByte(host, ':'); i >= 0 {
		if port := host[i+1:]; port != "" && strings.Trim(port, "0123456789") == "" {
			host = host[:i]
		}
	}

	return asciiLower(host)
}

// asciiLower is PHP's strtolower (ASCII only).
func asciiLower(s string) string {
	b := []byte(s)
	for i, c := range b {
		if 'A' <= c && c <= 'Z' {
			b[i] = c - 'A' + 'a'
		}
	}

	return string(b)
}

// under reports whether a path is a prefix or below it, by whole segments; "/" is every path,
// and a prefix ending in "$" is one exact path.
func under(path, prefix string) bool {
	if exact, ok := strings.CutSuffix(prefix, "$"); ok {
		return path == exact
	}
	if prefix == "/" || path == prefix {
		return true
	}
	rest, ok := strings.CutPrefix(path, prefix)

	return ok && strings.HasPrefix(rest, "/")
}

// asciiUpper is PHP's strtoupper (ASCII only).
func asciiUpper(s string) string {
	b := []byte(s)
	for i, c := range b {
		if 'a' <= c && c <= 'z' {
			b[i] = c - 'a' + 'A'
		}
	}

	return string(b)
}
