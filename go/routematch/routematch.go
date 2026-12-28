// Package routematch is Laravel 13's route selection (Illuminate\Routing\RouteCollection and
// AbstractRouteCollection, laravel/framework v13.45.0) over routes whose path and host are
// compiled to RE2 by Cognate's table compiler (crates/cognate-gen/src/connector.rs, `compile`, the
// one source of these regexes). It answers what PHP's router decides from the path, the host and
// the scheme: the route a method gets (First) and, when it gets none, the methods that would
// match (Alternates). What it is given (the method after any override, the host as Symfony's
// getHost() returns it) and what is done with the answer are the caller's.
package routematch

import (
	"fmt"
	"iter"
	"regexp"
	"slices"
	"strings"
	"unicode/utf8"
)

// Verbs is Router::$verbs (Illuminate/Routing/Router.php:136): the methods
// checkForAlternateVerbs tries, in this order.
var Verbs = []string{"GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "QUERY"}

// Route is one route in PHP's router order.
type Route struct {
	// Methods are the methods it is registered for (a GET route has HEAD too).
	Methods []string
	// Regex is its path regex, HostRegex its host regex ("" for a route without a domain).
	Regex     string
	HostRegex string
	// Scheme is "http" or "https" for a route registered for that scheme only, else "".
	Scheme string
	// Fallback marks Route::fallback(): it matches only when no other route does.
	Fallback bool
}

// Routes are compiled routes.
type Routes struct {
	routes   []compiled
	byMethod map[string][]int
	methods  []string
}

type compiled struct {
	Route
	path *regexp.Regexp
	host *regexp.Regexp
}

// RegexError is a route's regex that doesn't compile.
type RegexError struct {
	// Index is the route's position; Host whether its host regex is the one.
	Index int
	Host  bool
	Err   error
}

func (e *RegexError) Error() string {
	which := "regex"
	if e.Host {
		which = "host regex"
	}

	return fmt.Sprintf("route %d: the %s doesn't compile: %v", e.Index, which, e.Err)
}

func (e *RegexError) Unwrap() error {
	return e.Err
}

// Compile compiles routes, given in PHP's router order.
func Compile(routes []Route) (*Routes, error) {
	rs := &Routes{byMethod: map[string][]int{}}
	for i, r := range routes {
		path, err := regexp.Compile(r.Regex)
		if err != nil {
			return nil, &RegexError{Index: i, Err: err}
		}
		c := compiled{Route: r, path: path}
		if r.HostRegex != "" {
			host, err := regexp.Compile(r.HostRegex)
			if err != nil {
				return nil, &RegexError{Index: i, Host: true, Err: err}
			}
			c.host = host
		}
		rs.routes = append(rs.routes, c)
		for _, method := range r.Methods {
			rs.byMethod[method] = append(rs.byMethod[method], i)
			if !slices.Contains(rs.methods, method) {
				rs.methods = append(rs.methods, method)
			}
		}
	}

	return rs, nil
}

// Methods are the methods the routes are registered for, each once, in the order they appear.
func (rs *Routes) Methods() []string {
	return slices.Clone(rs.methods)
}

// RawURLDecode decodes a path as PHP's rawurldecode does: every "%" and two hex digits is that
// byte, and anything else, a "%" that doesn't start an escape and "+" included, stays as it is.
func RawURLDecode(s string) string {
	if !strings.Contains(s, "%") {
		return s
	}
	out := make([]byte, 0, len(s))
	for i := 0; i < len(s); i++ {
		if s[i] == '%' && i+2 < len(s) && isHex(s[i+1]) && isHex(s[i+2]) {
			out = append(out, unhex(s[i+1])<<4|unhex(s[i+2]))
			i += 2

			continue
		}
		out = append(out, s[i])
	}

	return string(out)
}

func isHex(c byte) bool {
	return ('0' <= c && c <= '9') || ('a' <= c && c <= 'f') || ('A' <= c && c <= 'F')
}

func unhex(c byte) byte {
	switch {
	case '0' <= c && c <= '9':
		return c - '0'
	case 'a' <= c && c <= 'f':
		return c - 'a' + 10
	default:
		return c - 'A' + 10
	}
}

// Normalize is the path PHP's UriValidator matches (Illuminate/Routing/Matching/UriValidator.php:
// 17-22: rtrim($request->getPathInfo(), '/') ?: '/', then rawurldecode()), and whether it is valid
// UTF-8: PHP's route regexes carry the u modifier, so a path that isn't matches no route.
func Normalize(rawPath string) (string, bool) {
	trimmed := strings.TrimRight(rawPath, "/")
	if trimmed == "" {
		trimmed = "/"
	}
	path := RawURLDecode(trimmed)

	return path, utf8.ValidString(path)
}

// First is matchAgainstRoutes for one method (Illuminate/Routing/AbstractRouteCollection.php:
// 79-96): the index of the first route registered for the method whose path, scheme and host
// match, a fallback route only when no other route does; -1 when none does. path is Normalize's,
// host the request's host as Symfony's getHost() returns it (lowercased, without the port).
func (rs *Routes) First(method, path, host string, secure bool) int {
	fallback := -1
	for _, i := range rs.byMethod[method] {
		if !rs.matches(i, path, host, secure) {
			continue
		}
		if rs.routes[i].Fallback {
			if fallback < 0 {
				fallback = i
			}

			continue
		}

		return i
	}

	return fallback
}

// Matching are the routes that match, in order, whether or not one is a fallback.
func (rs *Routes) Matching(method, path, host string, secure bool) iter.Seq[int] {
	return func(yield func(int) bool) {
		for _, i := range rs.byMethod[method] {
			if rs.matches(i, path, host, secure) && !yield(i) {
				return
			}
		}
	}
}

// Alternates is checkForAlternateVerbs (Illuminate/Routing/AbstractRouteCollection.php:56-69):
// the methods of Verbs, the request's own left out, for which a route (a fallback route
// included) matches the path, the scheme and the host. PHP answers OPTIONS with them in Allow and
// any other method with 405 when there are some (AbstractRouteCollection.php:38-42, 107-116).
func (rs *Routes) Alternates(method, path, host string, secure bool) []string {
	var others []string
	for _, verb := range Verbs {
		if verb != method && rs.First(verb, path, host, secure) >= 0 {
			others = append(others, verb)
		}
	}

	return others
}

// matches is Route::matches() without the method (Illuminate/Routing/Route.php:351-366 and its
// validators, 1464-1473): UriValidator, SchemeValidator (Matching/SchemeValidator.php:17-26) and
// HostValidator.
func (rs *Routes) matches(i int, path, host string, secure bool) bool {
	r := &rs.routes[i]
	if !r.path.MatchString(path) {
		return false
	}
	if r.Scheme != "" && (r.Scheme == "https") != secure {
		return false
	}

	return r.host == nil || r.host.MatchString(host)
}
