// Package front decides, before a generated app's router, which requests are PHP's.
//
// A generated app has the routes it could translate, and the PHP app has them all. The app's own
// router can't tell which one PHP would take: a route it doesn't have, or one PHP tries earlier,
// is unknown to it. So the generator writes PHP's whole list, in PHP's order and with the regexes
// the connector's table has (Cognate docs/connector.md), and says which routes are left to PHP.
// [Routes.Choose] matches a request with the connector's own matcher. Every request it doesn't
// give to PHP is the app's.
//
// The choice is made once, before any of the app's code runs. PHP's router checks it again.
package front

import (
	"bytes"
	"io"
	"net/http"
	"regexp"
	"strings"

	"github.com/brf-tech/cognate-laravel/go/bridge"
	"github.com/brf-tech/cognate-laravel/go/connector"
	"github.com/brf-tech/cognate-laravel/go/routematch"
)

// overrideBody is the most of a POST's body read to find its _method, as the connector's default.
const overrideBody = 1 << 20

// app is the owner of the routes that aren't PHP's.
const app = "app"

// Route is one route of the PHP app, in the order its router tries them.
type Route struct {
	// ID is its methods and URI as php artisan route:list shows them ("POST posts"), with
	// "//domain/" before the URI of a domain route.
	ID string
	// Methods are its methods (a GET route has HEAD too).
	Methods []string
	// Scheme is "http" or "https" for a route of that scheme only, else "".
	Scheme string
	// Regex is its path's regex, HostRegex its host's ("" for a route without a domain).
	Regex     string
	HostRegex string
	// Approx marks regexes that match more than PHP's do.
	Approx bool
	// PHP marks a route the app leaves to PHP.
	PHP bool
	// LookedAt marks a route the app answers, but for the requests whose input only PHP can judge.
	LookedAt bool
}

// Routes are PHP's routes, compiled.
type Routes struct {
	matcher *connector.Matcher
	// paths are the regexes of the paths, by the routes' IDs.
	paths map[string]*regexp.Regexp
	// asked are the routes PHP gets requests of, own the app's, for any method.
	asked *routematch.Routes
	own   *routematch.Routes
	// asks is whether PHP gets requests at all.
	asks bool
	// lookedAt are the IDs of the routes with LookedAt.
	lookedAt map[string]bool
}

// anyMethod is the one method the routes of asked and own are compiled for.
var anyMethod = []string{"ANY"}

// New compiles the routes, given in PHP's router order. A path computed from APP_KEY gets appKey's
// value. A regex that doesn't compile is an error.
func New(routes []Route, appKey string) (*Routes, error) {
	table := &connector.Table{}
	var asked, own []routematch.Route
	lookedAt := map[string]bool{}
	for _, r := range routes {
		r.Regex = bridge.Keyed(r.Regex, appKey)
		owner := app
		if r.PHP {
			owner = connector.PHP
		}
		entry := connector.Route{ID: r.ID, Methods: r.Methods, Regex: r.Regex, Approx: r.Approx, Owner: owner}
		if r.Scheme != "" {
			entry.Scheme = &r.Scheme
		}
		if r.HostRegex != "" {
			entry.HostRegex = &r.HostRegex
		}
		table.Routes = append(table.Routes, entry)

		path := routematch.Route{Methods: anyMethod, Regex: r.Regex, HostRegex: r.HostRegex, Scheme: r.Scheme}
		if r.PHP || r.LookedAt {
			asked = append(asked, path)
		}
		if !r.PHP {
			own = append(own, path)
			lookedAt[r.ID] = r.LookedAt
		}
	}
	matcher, err := connector.NewMatcher(table, connector.MatcherOptions{MaxOverrideBody: overrideBody})
	if err != nil {
		return nil, err
	}
	rs := &Routes{matcher: matcher, paths: map[string]*regexp.Regexp{}, lookedAt: lookedAt, asks: len(asked) > 0}
	for _, r := range table.Routes {
		if rs.paths[r.ID], err = regexp.Compile(r.Regex); err != nil {
			return nil, err
		}
	}
	if rs.asked, err = routematch.Compile(asked); err != nil {
		return nil, err
	}
	if rs.own, err = routematch.Compile(own); err != nil {
		return nil, err
	}

	return rs, nil
}

// Choice is where a request goes: PHP's with a Route or a Router, else the app's.
type Choice struct {
	// Route is the ID of PHP's route.
	Route string
	// Router is why only PHP's router can tell the route: "approx" or "unmatched"
	// (bridge.Client.ForwardRouter).
	Router string
	// Own is the ID of the app's own route, for one with LookedAt: the app looks at the input and
	// may still give the request to PHP's route of that name.
	Own string
}

// PHP reports whether the request is PHP's.
func (c Choice) PHP() bool {
	return c.Route != "" || c.Router != ""
}

// Choose says whose a request is. host is the client's host and secure whether it used HTTPS, as
// the app sees them behind trusted proxies. The body of a POST that may stand for another method
// is read, up to 1 MiB, and put back.
func (rs *Routes) Choose(r *http.Request, host string, secure bool) Choice {
	target := r.RequestURI
	raw, _, _ := strings.Cut(target, "?")
	path, ok := routematch.Normalize(raw)
	name := hostname(host)
	if rs.asks && (!ok || !strings.HasPrefix(target, "/") && target != "*") {
		// Bytes that aren't UTF-8, or a whole address: the check before PHP refuses both, whoever has the
		// route.
		return Choice{Router: connector.FallbackApprox}
	}
	if !ok || rs.asked.First(anyMethod[0], path, name, secure) < 0 {
		return Choice{}
	}
	decision := rs.matcher.Decide(connector.Request{
		Method: r.Method,
		Target: target,
		Host:   host,
		Secure: secure,
		Header: r.Header,
		Body:   peeker{r},
	})
	switch {
	case decision.Owner != connector.PHP && rs.lookedAt[decision.Route]:
		return Choice{Own: decision.Route}
	case decision.Owner != connector.PHP:
		return Choice{}
	case decision.Route != "":
		return Choice{Route: decision.Route}
	case decision.Fallback == connector.FallbackUnmatched && rs.own.First(anyMethod[0], path, name, secure) >= 0:
		// The app has the path too: it answers 405 and OPTIONS.
		return Choice{}
	default:
		return Choice{Router: decision.Fallback}
	}
}

// Parameter is the parameter name in the path of a request for the route id, decoded; nil when the
// path leaves it out.
func (rs *Routes) Parameter(r *http.Request, id, name string) any {
	raw, _, _ := strings.Cut(r.RequestURI, "?")
	path, ok := routematch.Normalize(raw)
	regex := rs.paths[id]
	if !ok || regex == nil {
		return nil
	}
	found, at := regex.FindStringSubmatchIndex(path), 2*regex.SubexpIndex(name)
	if found == nil || at < 0 || found[at] < 0 {
		return nil
	}

	return path[found[at]:found[at+1]]
}

// Body is the request's whole body when that is up to 1 MiB. The request keeps every byte.
func Body(r *http.Request) ([]byte, bool) {
	body, whole, err := peeker{r}.Peek(overrideBody)

	return body, whole && err == nil
}

// hostname is Symfony's getHost(): the host in lower case, without its port.
func hostname(host string) string {
	host = strings.TrimSpace(host)
	if i := strings.LastIndexByte(host, ':'); i >= 0 {
		if port := host[i+1:]; port != "" && strings.Trim(port, "0123456789") == "" {
			host = host[:i]
		}
	}

	return strings.ToLower(host)
}

// peeker reads the start of a request's body and leaves the request with its whole body.
type peeker struct {
	r *http.Request
}

func (p peeker) Peek(n int64) ([]byte, bool, error) {
	body := p.r.Body
	if body == nil || body == http.NoBody {
		return nil, true, nil
	}
	if p.r.ContentLength > n {
		return nil, false, nil
	}
	read, err := io.ReadAll(io.LimitReader(body, n+1))
	p.r.Body = struct {
		io.Reader
		io.Closer
	}{io.MultiReader(bytes.NewReader(read), body), body}
	if err != nil {
		return nil, false, err
	}
	if int64(len(read)) > n {
		return nil, false, nil
	}

	return read, true, nil
}
