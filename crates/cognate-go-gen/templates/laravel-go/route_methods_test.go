package main

import (
	"bytes"
	"encoding/base64"
	"io"
	"net/http/httptest"
	"slices"
	"strings"
	"testing"

	laravel "go.laravel.com"

	"app/bootstrap"
	"app/php"
)

// routeMethodsNotHere is php/tests/fixtures/route-methods.json's routes this app answers 501
// (not translated here): the routes the Go target can't answer in PHP's order (the report says
// why).
var routeMethodsNotHere = []string{}

// routeMethods501 is the requests of php/tests/fixtures/route-methods.json this target answers
// 501 by design, PHP's answer in the table all the same: method, path, the request's
// Content-Type and body (as the table has it), each with why. Each is a request of the table.
// All but the last are bodies Laravel Go's input parser refuses: its router parses every request's body
// before the route's handler (routing/table.go:244-246), so the route check reads it first and
// answers 501 for any error (php/input.go parseCheck), on a route that reads no input (kites) as
// on one that does (skiffs). PHP answers each with 200.
var routeMethods501 = append([][4]string{
	// Not JSON: PHP's json_decode() gives null, no input (skiffs validates the query's name).
	{"POST", "/route-methods/skiffs?name=q", "application/json", `{"name":`},
	{"GET", "/route-methods/kites", "application/json", `{"name":`},
	{"POST", "/route-methods/kites", "application/json", `{"name":`},
	// A file: $request->all() reads it with the input, which isn't read here (php/input.go
	// multipartBody).
	{"POST", "/route-methods/skiffs/docs", "multipart/form-data; boundary=route-methods-boundary", "--route-methods-boundary\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\nm\r\n--route-methods-boundary\r\nContent-Disposition: form-data; name=\"doc\"; filename=\"a.txt\"\r\nContent-Type: text/plain\r\n\r\nhello\r\n--route-methods-boundary--\r\n"},
}, parserRefused()...)

// parserRefused is the table's other requests Laravel Go's input parser refuses
// (RouteMethodsTest::parserRequests()), on kites and on skiffs?name=q.
func parserRefused() [][4]string {
	nested := func(depth int) string {
		return `{"name":"j","d":` + strings.Repeat("[", depth-1) + strings.Repeat("]", depth-1) + `}`
	}
	bodies := []string{
		// Not UTF-8 text (base64 in the table): json_decode() refuses it, no input.
		base64.StdEncoding.EncodeToString([]byte(`{"name":"` + string([]byte{0xff}) + `"}`)),
		// A lone surrogate escape: json_decode() refuses it, no input.
		`{"name":"` + string(rune(92)) + `ud800"}`,
		// A key twice: json_decode() keeps the last one; Go's JSON refuses it.
		`{"name":"j","name":"k"}`,
		// Nesting 65 deep: json_decode() reads up to 512 levels, Laravel Go up to 64
		// (web/input.go:148).
		nested(65),
		// Nesting 513 deep: past json_decode()'s 512 (no input) and Laravel Go's 64.
		nested(513),
		// 1002 fields: PHP doesn't count a JSON body's (max_input_vars is for forms and queries),
		// Laravel Go's Limits.Fields is 1000 (SERVER_MAX_INPUT_VARS).
		`{"name":"j","a":[` + strings.TrimSuffix(strings.Repeat("0,", 1000), ",") + `]}`,
	}
	var out [][4]string
	for _, path := range []string{"/route-methods/kites", "/route-methods/skiffs?name=q"} {
		for _, body := range bodies {
			out = append(out, [4]string{"POST", path, "application/json", body})
		}
		// A query of 1000 empty pairs: no input to PHP; Laravel Go counts its `&` against
		// Limits.Fields (web/input.go:60-63).
		query := path
		if !strings.Contains(path, "?") {
			query += "?"
		}
		out = append(out, [4]string{"POST", query + strings.Repeat("&", 1000), "", ""})
	}

	return out
}

// routeMethodsCases is php/tests/fixtures/route-methods.json, which PHP wrote (the example app's
// RouteMethodsTest): which route Laravel answers a request with, Accept: application/json and
// APP_DEBUG off, where routes on more and less specific paths take different methods or have
// where() constraints. PHP takes the routes of the request's method, then the first of them in
// its order whose regex matches; only when none does are the methods of the routes matching the
// path a 405's Allow (an OPTIONS request's 200), or none a 404. Each case: method, path, the
// request's Content-Type and body ("": no body), the body's encoding ("": the text itself;
// "base64": a body that isn't UTF-8 text), status, Allow ("": none), Content-Type,
// Cache-Control, the PHP route that answered ("": none), the body.
var routeMethodsCases = []struct {
	method, path string
	sentType     string
	sent         string
	sentEncoding string
	status       int
	allow        string
	contentType  string
	cacheControl string
	route        string
	body         string
}{
	{"GET", "/route-methods/quills/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/quills/{quill}", "route GET|HEAD route-methods/quills/{quill} quill=new"},
	{"HEAD", "/route-methods/quills/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/quills/{quill}", ""},
	{"POST", "/route-methods/quills/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/quills/new", "route POST route-methods/quills/new"},
	{"GET", "/route-methods/quills/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/quills/{quill}", "route GET|HEAD route-methods/quills/{quill} quill=7"},
	{"DELETE", "/route-methods/quills/new", "", "", "", 405, "GET, HEAD, POST", "application/json", "no-cache, private", "", "{\n    \"message\": \"The DELETE method is not supported for route route-methods/quills/new. Supported methods: GET, HEAD, POST.\"\n}"},
	{"OPTIONS", "/route-methods/quills/new", "", "", "", 200, "GET,HEAD,POST", "text/html; charset=utf-8", "no-cache, private", "", ""},
	{"POST", "/route-methods/quills/7", "", "", "", 405, "GET, HEAD", "application/json", "no-cache, private", "", "{\n    \"message\": \"The POST method is not supported for route route-methods/quills/7. Supported methods: GET, HEAD.\"\n}"},
	{"GET", "/route-methods/kites", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites", "route GET|HEAD route-methods/kites"},
	{"POST", "/route-methods/kites", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"},
	{"GET", "/route-methods/kites/create", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites/create", "route GET|HEAD route-methods/kites/create"},
	{"HEAD", "/route-methods/kites/create", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites/create", ""},
	{"PUT", "/route-methods/kites/create", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "PUT|PATCH route-methods/kites/{kite}", "route PUT|PATCH route-methods/kites/{kite} kite=create"},
	{"PATCH", "/route-methods/kites/create", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "PUT|PATCH route-methods/kites/{kite}", "route PUT|PATCH route-methods/kites/{kite} kite=create"},
	{"DELETE", "/route-methods/kites/create", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "DELETE route-methods/kites/{kite}", "route DELETE route-methods/kites/{kite} kite=create"},
	{"POST", "/route-methods/kites/create", "", "", "", 405, "GET, HEAD, PUT, PATCH, DELETE", "application/json", "no-cache, private", "", "{\n    \"message\": \"The POST method is not supported for route route-methods/kites/create. Supported methods: GET, HEAD, PUT, PATCH, DELETE.\"\n}"},
	{"GET", "/route-methods/kites/5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites/{kite}", "route GET|HEAD route-methods/kites/{kite} kite=5"},
	{"PUT", "/route-methods/kites/5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "PUT|PATCH route-methods/kites/{kite}", "route PUT|PATCH route-methods/kites/{kite} kite=5"},
	{"GET", "/route-methods/kites/5/edit", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites/{kite}/edit", "route GET|HEAD route-methods/kites/{kite}/edit kite=5"},
	{"GET", "/route-methods/spools/new", "", "", "", 405, "POST", "application/json", "no-cache, private", "", "{\n    \"message\": \"The GET method is not supported for route route-methods/spools/new. Supported methods: POST.\"\n}"},
	{"POST", "/route-methods/spools/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/spools/new", "route POST route-methods/spools/new"},
	{"GET", "/route-methods/spools/5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/spools/{spool}", "route GET|HEAD route-methods/spools/{spool} spool=5"},
	{"GET", "/route-methods/spools/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/spools/abc could not be found.\"\n}"},
	{"POST", "/route-methods/spools/5", "", "", "", 405, "GET, HEAD", "application/json", "no-cache, private", "", "{\n    \"message\": \"The POST method is not supported for route route-methods/spools/5. Supported methods: GET, HEAD.\"\n}"},
	{"OPTIONS", "/route-methods/spools/5", "", "", "", 200, "GET,HEAD", "text/html; charset=utf-8", "no-cache, private", "", ""},
	{"POST", "/route-methods/spools/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/spools/abc could not be found.\"\n}"},
	{"OPTIONS", "/route-methods/spools/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/spools/abc could not be found.\"\n}"},
	{"GET", "/route-methods/reels/5/wind", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/reels/{reel}/wind", "route GET|HEAD route-methods/reels/{reel}/wind reel=5"},
	{"GET", "/route-methods/reels/abc/wind", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/reels/{reel}/{step}", "route GET|HEAD route-methods/reels/{reel}/{step} reel=abc step=wind"},
	{"GET", "/route-methods/reels/abc/coil", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/reels/{reel}/{step}", "route GET|HEAD route-methods/reels/{reel}/{step} reel=abc step=coil"},
	{"POST", "/route-methods/reels/abc/wind", "", "", "", 405, "GET, HEAD", "application/json", "no-cache, private", "", "{\n    \"message\": \"The POST method is not supported for route route-methods/reels/abc/wind. Supported methods: GET, HEAD.\"\n}"},
	{"GET", "/route-methods/hooks/5/tie", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/hooks/{hook}/tie", "route GET|HEAD route-methods/hooks/{hook}/tie hook=5"},
	{"GET", "/route-methods/hooks/abc/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/hooks/{hook}/{knot}", "route GET|HEAD route-methods/hooks/{hook}/{knot} hook=abc knot=7"},
	{"GET", "/route-methods/hooks/abc/tie", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/hooks/abc/tie could not be found.\"\n}"},
	{"POST", "/route-methods/hooks/abc/tie", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/hooks/abc/tie could not be found.\"\n}"},
	{"GET", "/route-methods/maps/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/maps/{map?}", "route GET|HEAD route-methods/maps/{map?} map=new"},
	{"POST", "/route-methods/maps/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/maps/new", "route POST route-methods/maps/new"},
	{"GET", "/route-methods/maps/x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/maps/{map?}", "route GET|HEAD route-methods/maps/{map?} map=x"},
	{"GET", "/route-methods/maps", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/maps/{map?}", "route GET|HEAD route-methods/maps/{map?} map="},
	{"GET", "/route-methods/tags/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tags/{tag}", "route GET|HEAD route-methods/tags/{tag} tag=7"},
	{"GET", "/route-methods/tags/%D9%A3", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tags/{tag}", "route GET|HEAD route-methods/tags/{tag} tag=\u0663"},
	{"GET", "/route-methods/tags/%C3%A9", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/tags/%C3%A9 could not be found.\"\n}"},
	{"POST", "/route-methods/tags/7", "", "", "", 405, "GET, HEAD", "application/json", "no-cache, private", "", "{\n    \"message\": \"The POST method is not supported for route route-methods/tags/7. Supported methods: GET, HEAD.\"\n}"},
	{"GET", "/route-methods/notes/a%0Ab", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/notes/{note}", "route GET|HEAD route-methods/notes/{note} note=a\nb"},
	{"GET", "/route-methods/notes/a/b", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/notes/{note}", "route GET|HEAD route-methods/notes/{note} note=a/b"},
	{"GET", "/route-methods/pins/5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/pins/{pin}", "route GET|HEAD route-methods/pins/{pin} pin=5"},
	{"GET", "/route-methods/pins/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/pins/abc could not be found.\"\n}"},
	{"POST", "/route-methods/pins/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/pins/abc could not be found.\"\n}"},
	{"GET", "/route-methods/anchors/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/anchors/{anchor}", "route GET|HEAD route-methods/anchors/{anchor} anchor=7"},
	{"GET", "/route-methods/anchors/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/anchors/{word}", "route GET|HEAD route-methods/anchors/{word} word=new"},
	{"GET", "/route-methods/plies/ab-cd", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/plies/{ply}-{fold}", "route GET|HEAD route-methods/plies/{ply}-{fold} ply=ab fold=cd"},
	{"GET", "/route-methods/kinds", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kinds/{kind?}", "route GET|HEAD route-methods/kinds/{kind?} kind=all"},
	{"GET", "/route-methods/kinds/x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kinds/{kind?}", "route GET|HEAD route-methods/kinds/{kind?} kind=x"},
	{"GET", "/route-methods/pages", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/pages/{page?}", "route GET|HEAD route-methods/pages/{page?} page=1"},
	{"GET", "/route-methods/pages/3", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/pages/{page?}", "route GET|HEAD route-methods/pages/{page?} page=3"},
	{"GET", "/route-methods/shelves", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/shelves/{shelf?}", "route GET|HEAD route-methods/shelves/{shelf?} shelf=top"},
	{"GET", "/route-methods/shelves/low", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/shelves/{shelf?}", "route GET|HEAD route-methods/shelves/{shelf?} shelf=low"},
	{"GET", "/route-methods/trails", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/trails/{from?}/{to?}", "route GET|HEAD route-methods/trails/{from?}/{to?} from= to="},
	{"GET", "/route-methods/trails/a", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/trails/{from?}/{to?}", "route GET|HEAD route-methods/trails/{from?}/{to?} from=a to="},
	{"GET", "/route-methods/trails/a/b", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/trails/{from?}/{to?}", "route GET|HEAD route-methods/trails/{from?}/{to?} from=a to=b"},
	{"GET", "/route-methods/docks/1", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/docks/{dock}/{berth?}", "route GET|HEAD route-methods/docks/{dock}/{berth?} dock=1 berth="},
	{"GET", "/route-methods/docks/1/2", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/docks/{dock}/{berth?}", "route GET|HEAD route-methods/docks/{dock}/{berth?} dock=1 berth=2"},
	{"GET", "/route-methods/lanes", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/lanes/{lane?}", "route GET|HEAD route-methods/lanes/{lane?} lane="},
	{"GET", "/route-methods/lanes/5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/lanes/{lane?}", "route GET|HEAD route-methods/lanes/{lane?} lane=5"},
	{"GET", "/route-methods/lanes/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/lanes/abc could not be found.\"\n}"},
	{"GET", "/route-methods/badges", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/badges/{badge?}", "route GET|HEAD route-methods/badges/{badge?} badge=none"},
	{"GET", "/route-methods/badges/x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/badges/{badge?}", "route GET|HEAD route-methods/badges/{badge?} badge=x"},
	{"GET", "/route-methods/charts", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/charts/{map?}", "map="},
	{"GET", "/route-methods/seas", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/seas/{map?}", "map=sea"},
	{"GET", "/route-methods/seas/x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/seas/{map?}", "map=x"},
	{"GET", "/route-methods/tallies/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"},
	{"GET", "/route-methods/tallies/007", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"},
	{"GET", "/route-methods/tallies/00000000000000000000007", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"},
	{"GET", "/route-methods/tallies/+7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"},
	{"GET", "/route-methods/tallies/-7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=-7"},
	{"GET", "/route-methods/tallies/-0", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=0"},
	{"GET", "/route-methods/tallies/%207", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"},
	{"GET", "/route-methods/tallies/7%20", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"},
	{"GET", "/route-methods/tallies/%097", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"},
	{"GET", "/route-methods/tallies/7%0A", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"},
	{"GET", "/route-methods/tallies/%20", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/tallies/1.0", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=1"},
	{"GET", "/route-methods/tallies/1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=1"},
	{"GET", "/route-methods/tallies/-1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=-1"},
	{"GET", "/route-methods/tallies/.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=0"},
	{"GET", "/route-methods/tallies/1e3", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=1000"},
	{"GET", "/route-methods/tallies/1E3", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=1000"},
	{"GET", "/route-methods/tallies/1e100", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/tallies/9223372036854775807", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=9223372036854775807"},
	{"GET", "/route-methods/tallies/9223372036854775808", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/tallies/-9223372036854775808", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=-9223372036854775808"},
	{"GET", "/route-methods/tallies/-9223372036854775809", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=-9223372036854775808"},
	{"GET", "/route-methods/tallies/7abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/tallies/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/tallies/0x1A", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/tallies/1_000", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/tallies/%D9%A3", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/tallies/new", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"},
	{"POST", "/route-methods/tallies/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/tallies/new", "route POST route-methods/tallies/new"},
	{"GET", "/route-methods/pages/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/pages/{page?}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/pages/1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/pages/{page?}", "route GET|HEAD route-methods/pages/{page?} page=1"},
	{"GET", "/route-methods/pages/%207", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/pages/{page?}", "route GET|HEAD route-methods/pages/{page?} page=7"},
	{"GET", "/route-methods/buoys", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/buoys/{buoy?}", "route GET|HEAD route-methods/buoys/{buoy?} buoy="},
	{"GET", "/route-methods/buoys/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/buoys/{buoy?}", "route GET|HEAD route-methods/buoys/{buoy?} buoy=7"},
	{"GET", "/route-methods/buoys/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/buoys/{buoy?}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/buoys/1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/buoys/{buoy?}", "route GET|HEAD route-methods/buoys/{buoy?} buoy=1"},
	{"GET", "/route-methods/sums/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/sums/{sum}", "route GET|HEAD route-methods/sums/{sum} sum=7"},
	{"GET", "/route-methods/sums/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/sums/{sum}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/sums/1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/sums/{sum}", "route GET|HEAD route-methods/sums/{sum} sum=1"},
	{"GET", "/route-methods/sums/7abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/sums/{sum}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/stricts/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/stricts/{strict}", "route GET|HEAD route-methods/stricts/{strict} strict=7"},
	{"GET", "/route-methods/stricts/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/stricts/{strict}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/stricts/1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/stricts/{strict}", "route GET|HEAD route-methods/stricts/{strict} strict=1"},
	{"GET", "/route-methods/stricts/%207", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/stricts/{strict}", "route GET|HEAD route-methods/stricts/{strict} strict=7"},
	{"GET", "/route-methods/rafts/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/rafts/abc?name=x", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "{\n    \"message\": \"Server Error\"\n}"},
	{"GET", "/route-methods/rafts/7", "", "", "", 422, "", "application/json", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"},
	{"GET", "/route-methods/rafts/1.5", "", "", "", 422, "", "application/json", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"},
	{"POST", "/route-methods/skiffs", "application/x-www-form-urlencoded", "name=b", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=b"},
	{"POST", "/route-methods/skiffs", "application/x-www-form-urlencoded", "name=%20b%20", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=b"},
	{"POST", "/route-methods/skiffs", "application/x-www-form-urlencoded", "other=1", "", 422, "", "application/json", "no-cache, private", "POST route-methods/skiffs", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"},
	{"POST", "/route-methods/skiffs", "application/json", "{\"name\":\"j\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=j"},
	{"POST", "/route-methods/skiffs", "application/json", "{\"name\":\"\"}", "", 422, "", "application/json", "no-cache, private", "POST route-methods/skiffs", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"},
	{"POST", "/route-methods/skiffs", "", "", "", 422, "", "application/json", "no-cache, private", "POST route-methods/skiffs", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"},
	{"PUT", "/route-methods/skiffs", "application/x-www-form-urlencoded", "name=b", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "PUT route-methods/skiffs", "name=b"},
	{"GET", "/route-methods/rafts/7", "application/json", "{\"name\":\"j\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "route GET|HEAD route-methods/rafts/{raft} raft=7 name=j"},
	{"GET", "/route-methods/rafts/7?name=x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "route GET|HEAD route-methods/rafts/{raft} raft=7 name=x"},
	{"GET", "/route-methods/rafts/1.5?name=x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "route GET|HEAD route-methods/rafts/{raft} raft=1 name=x"},
	{"GET", "/route-methods/rafts/7", "application/x-www-form-urlencoded", "name=b", "", 422, "", "application/json", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"},
	{"GET", "/route-methods/rafts/7?name=x", "application/x-www-form-urlencoded", "name=b", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "route GET|HEAD route-methods/rafts/{raft} raft=7 name=x"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"j\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=j"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "[]", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "null", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", " ", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "[\"j\"]", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "\"j\"", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
	{"POST", "/route-methods/skiffs", "application/json", "[]", "", 422, "", "application/json", "no-cache, private", "POST route-methods/skiffs", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"},
	{"POST", "/route-methods/skiffs", "application/json", "null", "", 422, "", "application/json", "no-cache, private", "POST route-methods/skiffs", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"},
	{"POST", "/route-methods/skiffs", "text/json", "{\"name\":\"j\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=j"},
	{"POST", "/route-methods/skiffs", "multipart/form-data; boundary=route-methods-boundary", "--route-methods-boundary\u000d\nContent-Disposition: form-data; name=\"name\"\u000d\n\u000d\nm\u000d\n--route-methods-boundary--\u000d\n", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=m"},
	{"POST", "/route-methods/skiffs?name=q", "multipart/form-data; boundary=route-methods-boundary", "--route-methods-boundary\u000d\nContent-Disposition: form-data; name=\"other\"\u000d\n\u000d\n1\u000d\n--route-methods-boundary--\u000d\n", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
	{"POST", "/route-methods/skiffs/docs", "multipart/form-data; boundary=route-methods-boundary", "--route-methods-boundary\u000d\nContent-Disposition: form-data; name=\"name\"\u000d\n\u000d\nm\u000d\n--route-methods-boundary\u000d\nContent-Disposition: form-data; name=\"doc\"; filename=\"a.txt\"\u000d\nContent-Type: text/plain\u000d\n\u000d\nhello\u000d\n--route-methods-boundary--\u000d\n", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs/docs", "name=m"},
	{"GET", "/route-methods/kites", "application/json", "{\"name\":", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites", "route GET|HEAD route-methods/kites"},
	{"POST", "/route-methods/kites", "application/json", "{\"name\":", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"},
	{"POST", "/route-methods/nowhere", "application/json", "{\"name\":", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/nowhere could not be found.\"\n}"},
	{"POST", "/route-methods/kites", "application/json", "eyJuYW1lIjoi/yJ9", "base64", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"},
	{"POST", "/route-methods/kites", "application/json", "{\"name\":\"\\ud800\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"},
	{"POST", "/route-methods/kites", "application/json", "{\"name\":\"j\",\"name\":\"k\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"},
	{"POST", "/route-methods/kites", "application/json", "{\"name\":\"j\",\"d\":[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"},
	{"POST", "/route-methods/kites", "application/json", "{\"name\":\"j\",\"d\":[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"},
	{"POST", "/route-methods/kites", "application/json", "{\"name\":\"j\",\"a\":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"},
	{"POST", "/route-methods/kites?&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "eyJuYW1lIjoi/yJ9", "base64", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"\\ud800\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"j\",\"name\":\"k\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=k"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"j\",\"d\":[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=j"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"j\",\"d\":[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
	{"POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"j\",\"a\":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=j"},
	{"POST", "/route-methods/skiffs?name=q&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"},
}

// TestTheAppStartsAndRoutesLikePHP sends each request of the table to the app as main builds it,
// with APP_DEBUG off: the answer must be PHP's (status, Allow, Content-Type, Cache-Control, the
// body byte for byte; no body for HEAD), and a request PHP routed must answer the same again as
// the connector sends it (X-Cognate-Route naming the route that answered), whose route check must
// find that route. A route of routeMethodsNotHere answers 501 (the connector keeps it on PHP, so it
// never names it), and so does a request of routeMethods501, which must be a request of the
// table. Its name starts as TestTheAppStarts does, so `go test -run TestTheAppStarts .`
// runs both.
func TestTheAppStartsAndRoutesLikePHP(t *testing.T) {
	t.Setenv("APP_KEY", "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")
	t.Setenv("APP_DEBUG", "false")
	t.Setenv("COGNATE_BRIDGE_URL", "http://127.0.0.1:9")
	app, err := laravel.New(bootstrap.Options())
	if err != nil {
		t.Fatal(err)
	}
	defer app.Close()
	for _, r := range routeMethods501 {
		found := false
		for _, c := range routeMethodsCases {
			found = found || [4]string{c.method, c.path, c.sentType, c.sent} == r
		}
		if !found {
			t.Errorf("%q: answered 501 by design, but not a request of the table", r)
		}
	}
	for _, c := range routeMethodsCases {
		notHere := slices.Contains(routeMethodsNotHere, c.route)
		refused := slices.Contains(routeMethods501, [4]string{c.method, c.path, c.sentType, c.sent})
		claims := []string{""}
		if c.route != "" && !notHere {
			claims = append(claims, c.route)
		}
		// base64 is the table's only body encoding: any other is refused, never sent as text. Its
		// text must be the canonical base64 of the bytes (no line breaks, no stray bits).
		body := []byte(c.sent)
		switch c.sentEncoding {
		case "":
		case "base64":
			decoded, err := base64.StdEncoding.Strict().DecodeString(c.sent)
			if err != nil || base64.StdEncoding.EncodeToString(decoded) != c.sent {
				t.Fatalf("%s %s: a body that isn't base64: %v", c.method, c.path, err)
			}
			body = decoded
		default:
			t.Fatalf("%s %s: body_encoding %q, which this test doesn't know", c.method, c.path, c.sentEncoding)
		}
		for _, claim := range claims {
			var sent io.Reader
			if c.sentType != "" {
				sent = bytes.NewReader(body)
			}
			req := httptest.NewRequest(c.method, c.path, sent)
			req.Header.Set("Accept", "application/json")
			if c.sentType != "" {
				req.Header.Set("Content-Type", c.sentType)
			}
			if claim != "" {
				req.Header.Set("X-Cognate-Route", php.RouteHeader(claim))
			}
			res := httptest.NewRecorder()
			app.ServeHTTP(res, req)
			name := c.method + " " + c.path + " (X-Cognate-Route: " + claim + ")"
			if notHere || refused {
				if res.Code != 501 {
					t.Errorf("%s: %d, want 501", name, res.Code)
				}
				continue
			}
			if res.Code != c.status {
				t.Errorf("%s: %d, want %d\n%s", name, res.Code, c.status, res.Body)
				continue
			}
			for _, h := range [][2]string{{"Allow", c.allow}, {"Content-Type", c.contentType}, {"Cache-Control", c.cacheControl}} {
				if got := res.Header().Get(h[0]); got != h[1] {
					t.Errorf("%s: %s %q, want %q", name, h[0], got, h[1])
				}
			}
			if c.method != "HEAD" && res.Body.String() != c.body {
				t.Errorf("%s: body %q, want %q", name, res.Body.String(), c.body)
			}
		}
	}
}
