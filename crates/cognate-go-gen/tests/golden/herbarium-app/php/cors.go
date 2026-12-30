package php

import (
	"net/http"
	"slices"
	"strings"

	"go.laravel.com/web"
)

// CORS is Laravel's HandleCors with the app's config/cors.php, in the place of Laravel Go's own,
// which names an open or an only origin just to a request with an Origin. The rules are those of
// Illuminate/Http/Middleware/HandleCors.php and Fruitcake\Cors\CorsService. A nil list of origins,
// methods or headers allows everything (['*']).
type CORS struct {
	Paths []string
	// Origins may hold one * in an entry, for any characters.
	Origins []string
	Methods []string
	Headers []string
	Exposed []string
	// MaxAge is the seconds as PHP sends them; empty sends none.
	MaxAge      string
	Credentials bool
	// Unknown is why the settings aren't known: Paths are then those they may reach, whose routes
	// answer 501, and so does what the router would answer there itself.
	Unknown string
}

// Handle is HandleCors::handle.
func (c CORS) Handle(r *web.Request, next web.Next) *web.Response {
	if !r.Is(c.Paths...) {
		return next(r)
	}
	if c.Unknown != "" {
		res := next(r)
		if ofTheRouter(res) {
			return web.Fail(NotTranslatedHere(c.Unknown))
		}

		return res
	}
	if r.Method == http.MethodOptions && len(r.Header.Values("Access-Control-Request-Method")) > 0 {
		h := http.Header{"Cache-Control": {"no-cache, private"}}
		c.preflight(r.Request, h)
		AnsweredEarly(r)

		return &web.Response{Status: http.StatusNoContent, Header: h}
	}
	res := next(r)
	if res == nil {
		return nil
	}
	if res.Header == nil {
		res.Header = http.Header{}
	}
	c.actual(r.Request, res.Header)

	return res
}

// ofTheRouter reports whether Laravel Go's router answered itself: no route takes the request.
func ofTheRouter(res *web.Response) bool {
	return res != nil && (res.Status == http.StatusNotFound || res.Status == http.StatusMethodNotAllowed ||
		(res.Status == http.StatusOK && res.Header.Get("Allow") != ""))
}

// preflight is CorsService::handlePreflightRequest, and the Vary of HandleCors.
func (c CORS) preflight(r *http.Request, h http.Header) {
	c.allowOrigin(r, h)
	if h.Get("Access-Control-Allow-Origin") != "" {
		if c.Credentials {
			h.Set("Access-Control-Allow-Credentials", "true")
		}
		if c.Methods == nil {
			varyBy(h, "Access-Control-Request-Method")
			h.Set("Access-Control-Allow-Methods", strings.ToUpper(r.Header.Get("Access-Control-Request-Method")))
		} else {
			h.Set("Access-Control-Allow-Methods", strings.Join(c.Methods, ", "))
		}
		if c.Headers == nil {
			varyBy(h, "Access-Control-Request-Headers")
			h.Set("Access-Control-Allow-Headers", r.Header.Get("Access-Control-Request-Headers"))
		} else {
			h.Set("Access-Control-Allow-Headers", strings.ToLower(strings.Join(c.Headers, ", ")))
		}
		if c.MaxAge != "" {
			h.Set("Access-Control-Max-Age", c.MaxAge)
		}
	}
	varyBy(h, "Access-Control-Request-Method")
}

// actual is CorsService::addActualRequestHeaders, and the Vary of HandleCors.
func (c CORS) actual(r *http.Request, h http.Header) {
	if r.Method == http.MethodOptions {
		varyBy(h, "Access-Control-Request-Method")
	}
	c.allowOrigin(r, h)
	if h.Get("Access-Control-Allow-Origin") != "" {
		if c.Credentials {
			h.Set("Access-Control-Allow-Credentials", "true")
		}
		if len(c.Exposed) > 0 {
			h.Set("Access-Control-Expose-Headers", strings.Join(c.Exposed, ", "))
		}
	}
}

// allowOrigin is CorsService::configureAllowedOrigin: one origin without a * is named to every
// request.
func (c CORS) allowOrigin(r *http.Request, h http.Header) {
	switch {
	case c.Origins == nil && !c.Credentials:
		h.Set("Access-Control-Allow-Origin", "*")
	case len(c.Origins) == 1 && !strings.Contains(c.Origins[0], "*"):
		h.Set("Access-Control-Allow-Origin", c.Origins[0])
	default:
		if sent := r.Header.Values("Origin"); len(sent) > 0 && c.allows(sent[0]) {
			h.Set("Access-Control-Allow-Origin", sent[0])
		}
		varyBy(h, "Origin")
	}
}

// allows is CorsService::isOriginAllowed.
func (c CORS) allows(origin string) bool {
	return c.Origins == nil || slices.ContainsFunc(c.Origins, func(allowed string) bool {
		before, after, wild := strings.Cut(allowed, "*")

		return allowed == origin || wild && len(origin) >= len(before)+len(after) &&
			strings.HasPrefix(origin, before) && strings.HasSuffix(origin, after)
	})
}

// varyBy is CorsService::varyHeader: the name, once, behind the ones the response has.
func varyBy(h http.Header, name string) {
	has := h.Values("Vary")
	for _, v := range has {
		if slices.Contains(strings.FieldsFunc(v, func(r rune) bool { return r == ',' || r == ' ' }), name) {
			return
		}
	}
	if len(has) == 1 {
		h.Set("Vary", has[0]+", "+name)

		return
	}
	h.Add("Vary", name)
}
