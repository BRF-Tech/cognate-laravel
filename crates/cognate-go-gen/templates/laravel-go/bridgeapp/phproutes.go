package bridgeapp

import (
	"context"
	"sync"

	"github.com/brf-tech/cognate-laravel/go/front"
	"go.laravel.com/web"

	"app/php"
)

// The routes left to PHP (Cognate docs/generate.md, "Routes left to PHP"): the ones that aren't
// translated, or whose code may answer 501 to some request. PHP answers them whole. Of the app's
// own routes PHP answers the requests whose input only it can judge.
//
// This app's router has only its own routes and can't tell which one PHP would take. So the
// choice is made before it, from PHP's list in PHP's order (phpRoutes): Choose names the PHP route
// in the request's context when the request is PHP's, and ForwardLeft sends such a request there
// before any other middleware reads it. It looks at the input of a request for one of the app's own
// routes first, on a copy.
//
// Without COGNATE_BRIDGE_URL neither does anything, and the routes answer here as far as they are
// translated. Behind the connector, which sends PHP's requests to PHP itself, only the look at the
// input is left: the connector gets such a request back, signed, and sends it to PHP.

// leftKey holds the front.Choice of a request.
type leftKey struct{}

// leftRoutes are phpRoutes, compiled once Setup has read APP_KEY: a path may be computed from it.
var leftRoutes = sync.OnceValue(func() *front.Routes {
	routes, err := front.New(phpRoutes, appKey)
	if err != nil {
		panic("PHP's routes: " + err.Error())
	}

	return routes
})

// leftToPHP is where in PHP a request goes, if Choose found it to be PHP's.
func leftToPHP(ctx context.Context) (front.Choice, bool) {
	choice, ok := ctx.Value(leftKey{}).(front.Choice)

	return choice, ok && choice.PHP()
}

// Choose says whose the request is, once.
var Choose = web.MiddlewareFunc(func(r *web.Request, next web.Next) *web.Response {
	if Client == nil || php.BehindConnector() {
		return next(r)
	}
	choice := leftRoutes().Choose(r.Request, r.Host, r.IsSecure())
	if choice == (front.Choice{}) {
		return next(r)
	}

	return next(r.WithContext(context.WithValue(r.Context(), leftKey{}, choice)))
})

// ForwardLeft has PHP answer the request Choose found to be its.
var ForwardLeft = web.MiddlewareFunc(func(r *web.Request, next web.Next) *web.Response {
	choice, ok := leftToPHP(r.Context())
	switch {
	case !ok:
		return next(r)
	case choice.Route != "":
		return Client.AnswerRoute(r, choice.Route)
	default:
		return Client.AnswerRouter(r, choice.Router)
	}
})
