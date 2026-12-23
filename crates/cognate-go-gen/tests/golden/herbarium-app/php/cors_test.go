package php

import (
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"testing"

	"go.laravel.com/web"
)

// corsAnswer is what c gives a request with this Origin: the headers, sorted, without their common
// prefix.
func corsAnswer(c CORS, preflight bool, origin string) string {
	r := httptest.NewRequest(http.MethodGet, "/api/quays", nil)
	if origin != "" {
		r.Header.Set("Origin", origin)
	}
	h := http.Header{}
	if preflight {
		r.Method = http.MethodOptions
		r.Header.Set("Access-Control-Request-Method", "post")
		r.Header.Set("Access-Control-Request-Headers", "x-Tide")
		c.preflight(r, h)
	} else {
		c.actual(r, h)
	}
	var lines []string
	for name, values := range h {
		for _, v := range values {
			lines = append(lines, strings.TrimPrefix(name, "Access-Control-")+": "+v)
		}
	}
	slices.Sort(lines)

	return strings.Join(lines, "|")
}

func TestCORSHeadersArePHPs(t *testing.T) {
	const quay = "https://quay.example"
	maxAge := CORS{MaxAge: "0"}
	named := CORS{
		Origins: []string{quay, "https://*.pier.example"}, Methods: []string{"GET", "POST"},
		Headers: []string{"X-Tide", "Accept"}, Exposed: []string{"X-Tide", "X-Moon"}, MaxAge: "600", Credentials: true,
	}
	only := CORS{Origins: []string{quay}, MaxAge: "0"}
	mirror := CORS{Credentials: true}
	for _, c := range []struct {
		name      string
		cors      CORS
		preflight bool
		origin    string
		want      string
	}{
		{"open", maxAge, false, "", "Allow-Origin: *"},
		{"open with an origin", maxAge, false, quay, "Allow-Origin: *"},
		{"only", only, false, "", "Allow-Origin: " + quay},
		{"only with another", only, false, "https://other.example", "Allow-Origin: " + quay},
		{"named", named, false, quay, "Allow-Credentials: true|Allow-Origin: " + quay + "|Expose-Headers: X-Tide, X-Moon|Vary: Origin"},
		{"wildcard", named, false, "https://north.pier.example", "Allow-Credentials: true|Allow-Origin: https://north.pier.example|Expose-Headers: X-Tide, X-Moon|Vary: Origin"},
		{"not on the list", named, false, "https://other.example", "Vary: Origin"},
		{"short of the wildcard", named, false, "https://pier.example", "Vary: Origin"},
		{"no origin", named, false, "", "Vary: Origin"},
		{"credentials", mirror, false, quay, "Allow-Credentials: true|Allow-Origin: " + quay + "|Vary: Origin"},
		{"credentials without an origin", mirror, false, "", "Vary: Origin"},
		{"preflight, open", maxAge, true, quay, "Allow-Headers: x-Tide|Allow-Methods: POST|Allow-Origin: *|Max-Age: 0|Vary: Access-Control-Request-Method, Access-Control-Request-Headers"},
		{"preflight, named", named, true, quay, "Allow-Credentials: true|Allow-Headers: x-tide, accept|Allow-Methods: GET, POST|Allow-Origin: " + quay + "|Max-Age: 600|Vary: Origin, Access-Control-Request-Method"},
		{"preflight, not on the list", named, true, "https://other.example", "Vary: Origin, Access-Control-Request-Method"},
	} {
		if got := corsAnswer(c.cors, c.preflight, c.origin); got != c.want {
			t.Errorf("%s:\n got %s\nwant %s", c.name, got, c.want)
		}
	}
}

// A preflight request PHP's settings answer never reaches the router; one whose settings aren't
// known is a 501 where the router would have answered, and any other answer stays.
func TestAPreflightRequest(t *testing.T) {
	ask := func(c CORS, path string, routers *web.Response) *web.Response {
		r := httptest.NewRequest(http.MethodOptions, path, nil)
		r.Header.Set("Access-Control-Request-Method", "POST")

		return c.Handle(web.NewRequest(r), func(*web.Request) *web.Response { return routers })
	}
	allow := func() *web.Response {
		return &web.Response{Status: http.StatusOK, Header: http.Header{"Allow": {"GET,HEAD"}}}
	}
	known, unknown := CORS{Paths: []string{"api/*"}}, CORS{Paths: []string{"api/*"}, Unknown: "config/cors.php computes `paths`"}
	if res := ask(known, "/api/quays", allow()); res.Status != http.StatusNoContent || res.Header.Get("Access-Control-Allow-Origin") != "*" {
		t.Errorf("a preflight request: %d %v", res.Status, res.Header)
	}
	if res := ask(known, "/quays", allow()); res.Status != http.StatusOK || len(res.Header) != 1 {
		t.Errorf("a path without CORS: %d %v", res.Status, res.Header)
	}
	if res := ask(unknown, "/api/quays", allow()); res.Status != http.StatusNotImplemented {
		t.Errorf("unknown settings: %d, want 501", res.Status)
	}
	if res := ask(unknown, "/api/quays", &web.Response{Status: http.StatusNoContent, Header: http.Header{}}); res.Status != http.StatusNoContent {
		t.Errorf("an answer that isn't the router's: %d", res.Status)
	}
	missing := func(*web.Request) *web.Response {
		return &web.Response{Status: http.StatusNotFound, Header: http.Header{}}
	}
	if res := unknown.Handle(web.NewRequest(httptest.NewRequest(http.MethodGet, "/api/none", nil)), missing); res.Status != http.StatusNotImplemented {
		t.Errorf("no route, unknown settings: %d, want 501", res.Status)
	}
}

// PHP's answer to an OPTIONS request without a route keeps the CORS headers.
func TestAnOptionsAnswerKeepsItsCORSHeaders(t *testing.T) {
	r := web.NewRequest(httptest.NewRequest(http.MethodOptions, "/api/quays", nil))
	res := CORS{Paths: []string{"api/*"}}.Handle(r, func(*web.Request) *web.Response {
		return &web.Response{Status: http.StatusOK, Header: http.Header{"Allow": {"GET, HEAD, POST"}}}
	})
	res = routerOptions(r, res)
	if got := res.Header; got.Get("Allow") != "GET,HEAD,POST" || got.Get("Access-Control-Allow-Origin") != "*" || got.Get("Vary") != "Access-Control-Request-Method" {
		t.Errorf("headers %v", got)
	}
}
