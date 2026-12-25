
/// php/tests/fixtures/route-methods.json's routes this app answers 501 (not translated here):
/// the routes the Rust target can't answer in PHP's order (the report says why).
const ROUTE_METHODS_NOT_HERE: &[&str] = &[];

/// The requests of php/tests/fixtures/route-methods.json this target answers 501 by design, PHP's
/// answer in the table all the same: (method, path, the request's `Content-Type`, its body), each
/// with why. Each is a request of the table (src/http/php_input.rs answers it).
const ROUTE_METHODS_501: &[(&str, &str, &str, &str)] = &[
    // laravel-rust 0.1.5 reads a `text/json` body as no input (`BodyKind::of`,
    // http/request.rs:116-133), where PHP's isJson() reads it as JSON (`/json` in the type).
    ("POST", "/route-methods/skiffs", "text/json", "{\"name\":\"j\"}"),
    // laravel-rust 0.1.5 answers 400 on a blank JSON body (serde_json refuses it,
    // http/request.rs:841-845), where PHP's json_decode() gives null and the input is the query.
    ("POST", "/route-methods/skiffs?name=q", "application/json", " "),
    // laravel-rust 0.1.5 answers 400 on a body that isn't JSON (http/request.rs:841-845), where
    // PHP's json_decode() gives null and the input is the query.
    ("POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":"),
    // laravel-rust 0.1.5 answers 400 on a JSON body that isn't UTF-8 text (base64 in the table),
    // on a lone surrogate escape and on nesting past serde_json's 128 levels (513 here)
    // (http/request.rs:841-845), where PHP's json_decode() gives null and the input is the query.
    ("POST", "/route-methods/skiffs?name=q", "application/json", "eyJuYW1lIjoi/yJ9"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"\\ud800\"}"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"j\",\"d\":[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]}"),
];

/// A case of php/tests/fixtures/route-methods.json: (method, path, the request's `Content-Type`
/// and body (`""`: no body), the body's encoding (`""`: the text itself; `base64`: a body that
/// isn't UTF-8 text), status, `Allow` (`""`: none), `Content-Type`, `Cache-Control`, the PHP route
/// that answered (`""`: none), the body).
type RouteMethodsCase = (&'static str, &'static str, &'static str, &'static str, &'static str, u16, &'static str, &'static str, &'static str, &'static str, &'static str);

/// php/tests/fixtures/route-methods.json, which PHP wrote (the example app's `RouteMethodsTest`):
/// which route Laravel answers a request with, `Accept: application/json` and `APP_DEBUG` off,
/// where routes on more and less specific paths take different methods or have `where()`
/// constraints. PHP takes the routes of the request's method, then the first of them in its order
/// whose regex matches; only when none does are the methods of the routes matching the path a
/// 405's `Allow` (an `OPTIONS` request's 200), or none a 404.
const ROUTE_METHODS_CASES: &[RouteMethodsCase] = &[
    ("GET", "/route-methods/quills/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/quills/{quill}", "route GET|HEAD route-methods/quills/{quill} quill=new"),
    ("HEAD", "/route-methods/quills/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/quills/{quill}", ""),
    ("POST", "/route-methods/quills/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/quills/new", "route POST route-methods/quills/new"),
    ("GET", "/route-methods/quills/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/quills/{quill}", "route GET|HEAD route-methods/quills/{quill} quill=7"),
    ("DELETE", "/route-methods/quills/new", "", "", "", 405, "GET, HEAD, POST", "application/json", "no-cache, private", "", "{\n    \"message\": \"The DELETE method is not supported for route route-methods/quills/new. Supported methods: GET, HEAD, POST.\"\n}"),
    ("OPTIONS", "/route-methods/quills/new", "", "", "", 200, "GET,HEAD,POST", "text/html; charset=utf-8", "no-cache, private", "", ""),
    ("POST", "/route-methods/quills/7", "", "", "", 405, "GET, HEAD", "application/json", "no-cache, private", "", "{\n    \"message\": \"The POST method is not supported for route route-methods/quills/7. Supported methods: GET, HEAD.\"\n}"),
    ("GET", "/route-methods/kites", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites", "route GET|HEAD route-methods/kites"),
    ("POST", "/route-methods/kites", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"),
    ("GET", "/route-methods/kites/create", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites/create", "route GET|HEAD route-methods/kites/create"),
    ("HEAD", "/route-methods/kites/create", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites/create", ""),
    ("PUT", "/route-methods/kites/create", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "PUT|PATCH route-methods/kites/{kite}", "route PUT|PATCH route-methods/kites/{kite} kite=create"),
    ("PATCH", "/route-methods/kites/create", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "PUT|PATCH route-methods/kites/{kite}", "route PUT|PATCH route-methods/kites/{kite} kite=create"),
    ("DELETE", "/route-methods/kites/create", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "DELETE route-methods/kites/{kite}", "route DELETE route-methods/kites/{kite} kite=create"),
    ("POST", "/route-methods/kites/create", "", "", "", 405, "GET, HEAD, PUT, PATCH, DELETE", "application/json", "no-cache, private", "", "{\n    \"message\": \"The POST method is not supported for route route-methods/kites/create. Supported methods: GET, HEAD, PUT, PATCH, DELETE.\"\n}"),
    ("GET", "/route-methods/kites/5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites/{kite}", "route GET|HEAD route-methods/kites/{kite} kite=5"),
    ("PUT", "/route-methods/kites/5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "PUT|PATCH route-methods/kites/{kite}", "route PUT|PATCH route-methods/kites/{kite} kite=5"),
    ("GET", "/route-methods/kites/5/edit", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites/{kite}/edit", "route GET|HEAD route-methods/kites/{kite}/edit kite=5"),
    ("GET", "/route-methods/spools/new", "", "", "", 405, "POST", "application/json", "no-cache, private", "", "{\n    \"message\": \"The GET method is not supported for route route-methods/spools/new. Supported methods: POST.\"\n}"),
    ("POST", "/route-methods/spools/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/spools/new", "route POST route-methods/spools/new"),
    ("GET", "/route-methods/spools/5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/spools/{spool}", "route GET|HEAD route-methods/spools/{spool} spool=5"),
    ("GET", "/route-methods/spools/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/spools/abc could not be found.\"\n}"),
    ("POST", "/route-methods/spools/5", "", "", "", 405, "GET, HEAD", "application/json", "no-cache, private", "", "{\n    \"message\": \"The POST method is not supported for route route-methods/spools/5. Supported methods: GET, HEAD.\"\n}"),
    ("OPTIONS", "/route-methods/spools/5", "", "", "", 200, "GET,HEAD", "text/html; charset=utf-8", "no-cache, private", "", ""),
    ("POST", "/route-methods/spools/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/spools/abc could not be found.\"\n}"),
    ("OPTIONS", "/route-methods/spools/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/spools/abc could not be found.\"\n}"),
    ("GET", "/route-methods/reels/5/wind", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/reels/{reel}/wind", "route GET|HEAD route-methods/reels/{reel}/wind reel=5"),
    ("GET", "/route-methods/reels/abc/wind", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/reels/{reel}/{step}", "route GET|HEAD route-methods/reels/{reel}/{step} reel=abc step=wind"),
    ("GET", "/route-methods/reels/abc/coil", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/reels/{reel}/{step}", "route GET|HEAD route-methods/reels/{reel}/{step} reel=abc step=coil"),
    ("POST", "/route-methods/reels/abc/wind", "", "", "", 405, "GET, HEAD", "application/json", "no-cache, private", "", "{\n    \"message\": \"The POST method is not supported for route route-methods/reels/abc/wind. Supported methods: GET, HEAD.\"\n}"),
    ("GET", "/route-methods/hooks/5/tie", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/hooks/{hook}/tie", "route GET|HEAD route-methods/hooks/{hook}/tie hook=5"),
    ("GET", "/route-methods/hooks/abc/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/hooks/{hook}/{knot}", "route GET|HEAD route-methods/hooks/{hook}/{knot} hook=abc knot=7"),
    ("GET", "/route-methods/hooks/abc/tie", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/hooks/abc/tie could not be found.\"\n}"),
    ("POST", "/route-methods/hooks/abc/tie", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/hooks/abc/tie could not be found.\"\n}"),
    ("GET", "/route-methods/maps/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/maps/{map?}", "route GET|HEAD route-methods/maps/{map?} map=new"),
    ("POST", "/route-methods/maps/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/maps/new", "route POST route-methods/maps/new"),
    ("GET", "/route-methods/maps/x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/maps/{map?}", "route GET|HEAD route-methods/maps/{map?} map=x"),
    ("GET", "/route-methods/maps", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/maps/{map?}", "route GET|HEAD route-methods/maps/{map?} map="),
    ("GET", "/route-methods/tags/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tags/{tag}", "route GET|HEAD route-methods/tags/{tag} tag=7"),
    ("GET", "/route-methods/tags/%D9%A3", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tags/{tag}", "route GET|HEAD route-methods/tags/{tag} tag=\u{663}"),
    ("GET", "/route-methods/tags/%C3%A9", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/tags/%C3%A9 could not be found.\"\n}"),
    ("POST", "/route-methods/tags/7", "", "", "", 405, "GET, HEAD", "application/json", "no-cache, private", "", "{\n    \"message\": \"The POST method is not supported for route route-methods/tags/7. Supported methods: GET, HEAD.\"\n}"),
    ("GET", "/route-methods/notes/a%0Ab", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/notes/{note}", "route GET|HEAD route-methods/notes/{note} note=a\nb"),
    ("GET", "/route-methods/notes/a/b", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/notes/{note}", "route GET|HEAD route-methods/notes/{note} note=a/b"),
    ("GET", "/route-methods/pins/5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/pins/{pin}", "route GET|HEAD route-methods/pins/{pin} pin=5"),
    ("GET", "/route-methods/pins/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/pins/abc could not be found.\"\n}"),
    ("POST", "/route-methods/pins/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/pins/abc could not be found.\"\n}"),
    ("GET", "/route-methods/anchors/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/anchors/{anchor}", "route GET|HEAD route-methods/anchors/{anchor} anchor=7"),
    ("GET", "/route-methods/anchors/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/anchors/{word}", "route GET|HEAD route-methods/anchors/{word} word=new"),
    ("GET", "/route-methods/plies/ab-cd", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/plies/{ply}-{fold}", "route GET|HEAD route-methods/plies/{ply}-{fold} ply=ab fold=cd"),
    ("GET", "/route-methods/kinds", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kinds/{kind?}", "route GET|HEAD route-methods/kinds/{kind?} kind=all"),
    ("GET", "/route-methods/kinds/x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kinds/{kind?}", "route GET|HEAD route-methods/kinds/{kind?} kind=x"),
    ("GET", "/route-methods/pages", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/pages/{page?}", "route GET|HEAD route-methods/pages/{page?} page=1"),
    ("GET", "/route-methods/pages/3", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/pages/{page?}", "route GET|HEAD route-methods/pages/{page?} page=3"),
    ("GET", "/route-methods/shelves", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/shelves/{shelf?}", "route GET|HEAD route-methods/shelves/{shelf?} shelf=top"),
    ("GET", "/route-methods/shelves/low", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/shelves/{shelf?}", "route GET|HEAD route-methods/shelves/{shelf?} shelf=low"),
    ("GET", "/route-methods/trails", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/trails/{from?}/{to?}", "route GET|HEAD route-methods/trails/{from?}/{to?} from= to="),
    ("GET", "/route-methods/trails/a", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/trails/{from?}/{to?}", "route GET|HEAD route-methods/trails/{from?}/{to?} from=a to="),
    ("GET", "/route-methods/trails/a/b", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/trails/{from?}/{to?}", "route GET|HEAD route-methods/trails/{from?}/{to?} from=a to=b"),
    ("GET", "/route-methods/docks/1", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/docks/{dock}/{berth?}", "route GET|HEAD route-methods/docks/{dock}/{berth?} dock=1 berth="),
    ("GET", "/route-methods/docks/1/2", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/docks/{dock}/{berth?}", "route GET|HEAD route-methods/docks/{dock}/{berth?} dock=1 berth=2"),
    ("GET", "/route-methods/lanes", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/lanes/{lane?}", "route GET|HEAD route-methods/lanes/{lane?} lane="),
    ("GET", "/route-methods/lanes/5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/lanes/{lane?}", "route GET|HEAD route-methods/lanes/{lane?} lane=5"),
    ("GET", "/route-methods/lanes/abc", "", "", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/lanes/abc could not be found.\"\n}"),
    ("GET", "/route-methods/badges", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/badges/{badge?}", "route GET|HEAD route-methods/badges/{badge?} badge=none"),
    ("GET", "/route-methods/badges/x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/badges/{badge?}", "route GET|HEAD route-methods/badges/{badge?} badge=x"),
    ("GET", "/route-methods/charts", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/charts/{map?}", "map="),
    ("GET", "/route-methods/seas", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/seas/{map?}", "map=sea"),
    ("GET", "/route-methods/seas/x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/seas/{map?}", "map=x"),
    ("GET", "/route-methods/tallies/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"),
    ("GET", "/route-methods/tallies/007", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"),
    ("GET", "/route-methods/tallies/00000000000000000000007", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"),
    ("GET", "/route-methods/tallies/+7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"),
    ("GET", "/route-methods/tallies/-7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=-7"),
    ("GET", "/route-methods/tallies/-0", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=0"),
    ("GET", "/route-methods/tallies/%207", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"),
    ("GET", "/route-methods/tallies/7%20", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"),
    ("GET", "/route-methods/tallies/%097", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"),
    ("GET", "/route-methods/tallies/7%0A", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=7"),
    ("GET", "/route-methods/tallies/%20", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/tallies/1.0", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=1"),
    ("GET", "/route-methods/tallies/1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=1"),
    ("GET", "/route-methods/tallies/-1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=-1"),
    ("GET", "/route-methods/tallies/.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=0"),
    ("GET", "/route-methods/tallies/1e3", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=1000"),
    ("GET", "/route-methods/tallies/1E3", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=1000"),
    ("GET", "/route-methods/tallies/1e100", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/tallies/9223372036854775807", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=9223372036854775807"),
    ("GET", "/route-methods/tallies/9223372036854775808", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/tallies/-9223372036854775808", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=-9223372036854775808"),
    ("GET", "/route-methods/tallies/-9223372036854775809", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "route GET|HEAD route-methods/tallies/{tally} tally=-9223372036854775808"),
    ("GET", "/route-methods/tallies/7abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/tallies/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/tallies/0x1A", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/tallies/1_000", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/tallies/%D9%A3", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/tallies/new", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/tallies/{tally}", "{\n    \"message\": \"Server Error\"\n}"),
    ("POST", "/route-methods/tallies/new", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/tallies/new", "route POST route-methods/tallies/new"),
    ("GET", "/route-methods/pages/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/pages/{page?}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/pages/1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/pages/{page?}", "route GET|HEAD route-methods/pages/{page?} page=1"),
    ("GET", "/route-methods/pages/%207", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/pages/{page?}", "route GET|HEAD route-methods/pages/{page?} page=7"),
    ("GET", "/route-methods/buoys", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/buoys/{buoy?}", "route GET|HEAD route-methods/buoys/{buoy?} buoy="),
    ("GET", "/route-methods/buoys/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/buoys/{buoy?}", "route GET|HEAD route-methods/buoys/{buoy?} buoy=7"),
    ("GET", "/route-methods/buoys/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/buoys/{buoy?}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/buoys/1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/buoys/{buoy?}", "route GET|HEAD route-methods/buoys/{buoy?} buoy=1"),
    ("GET", "/route-methods/sums/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/sums/{sum}", "route GET|HEAD route-methods/sums/{sum} sum=7"),
    ("GET", "/route-methods/sums/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/sums/{sum}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/sums/1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/sums/{sum}", "route GET|HEAD route-methods/sums/{sum} sum=1"),
    ("GET", "/route-methods/sums/7abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/sums/{sum}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/stricts/7", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/stricts/{strict}", "route GET|HEAD route-methods/stricts/{strict} strict=7"),
    ("GET", "/route-methods/stricts/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/stricts/{strict}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/stricts/1.5", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/stricts/{strict}", "route GET|HEAD route-methods/stricts/{strict} strict=1"),
    ("GET", "/route-methods/stricts/%207", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/stricts/{strict}", "route GET|HEAD route-methods/stricts/{strict} strict=7"),
    ("GET", "/route-methods/rafts/abc", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/rafts/abc?name=x", "", "", "", 500, "", "application/json", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "{\n    \"message\": \"Server Error\"\n}"),
    ("GET", "/route-methods/rafts/7", "", "", "", 422, "", "application/json", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"),
    ("GET", "/route-methods/rafts/1.5", "", "", "", 422, "", "application/json", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"),
    ("POST", "/route-methods/skiffs", "application/x-www-form-urlencoded", "name=b", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=b"),
    ("POST", "/route-methods/skiffs", "application/x-www-form-urlencoded", "name=%20b%20", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=b"),
    ("POST", "/route-methods/skiffs", "application/x-www-form-urlencoded", "other=1", "", 422, "", "application/json", "no-cache, private", "POST route-methods/skiffs", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"),
    ("POST", "/route-methods/skiffs", "application/json", "{\"name\":\"j\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=j"),
    ("POST", "/route-methods/skiffs", "application/json", "{\"name\":\"\"}", "", 422, "", "application/json", "no-cache, private", "POST route-methods/skiffs", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"),
    ("POST", "/route-methods/skiffs", "", "", "", 422, "", "application/json", "no-cache, private", "POST route-methods/skiffs", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"),
    ("PUT", "/route-methods/skiffs", "application/x-www-form-urlencoded", "name=b", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "PUT route-methods/skiffs", "name=b"),
    ("GET", "/route-methods/rafts/7", "application/json", "{\"name\":\"j\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "route GET|HEAD route-methods/rafts/{raft} raft=7 name=j"),
    ("GET", "/route-methods/rafts/7?name=x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "route GET|HEAD route-methods/rafts/{raft} raft=7 name=x"),
    ("GET", "/route-methods/rafts/1.5?name=x", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "route GET|HEAD route-methods/rafts/{raft} raft=1 name=x"),
    ("GET", "/route-methods/rafts/7", "application/x-www-form-urlencoded", "name=b", "", 422, "", "application/json", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"),
    ("GET", "/route-methods/rafts/7?name=x", "application/x-www-form-urlencoded", "name=b", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/rafts/{raft}", "route GET|HEAD route-methods/rafts/{raft} raft=7 name=x"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"j\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=j"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "[]", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "null", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", " ", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "[\"j\"]", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "\"j\"", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
    ("POST", "/route-methods/skiffs", "application/json", "[]", "", 422, "", "application/json", "no-cache, private", "POST route-methods/skiffs", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"),
    ("POST", "/route-methods/skiffs", "application/json", "null", "", 422, "", "application/json", "no-cache, private", "POST route-methods/skiffs", "{\"message\":\"The name field is required.\",\"errors\":{\"name\":[\"The name field is required.\"]}}"),
    ("POST", "/route-methods/skiffs", "text/json", "{\"name\":\"j\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=j"),
    ("POST", "/route-methods/skiffs", "multipart/form-data; boundary=route-methods-boundary", "--route-methods-boundary\u{d}\nContent-Disposition: form-data; name=\"name\"\u{d}\n\u{d}\nm\u{d}\n--route-methods-boundary--\u{d}\n", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=m"),
    ("POST", "/route-methods/skiffs?name=q", "multipart/form-data; boundary=route-methods-boundary", "--route-methods-boundary\u{d}\nContent-Disposition: form-data; name=\"other\"\u{d}\n\u{d}\n1\u{d}\n--route-methods-boundary--\u{d}\n", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
    ("POST", "/route-methods/skiffs/docs", "multipart/form-data; boundary=route-methods-boundary", "--route-methods-boundary\u{d}\nContent-Disposition: form-data; name=\"name\"\u{d}\n\u{d}\nm\u{d}\n--route-methods-boundary\u{d}\nContent-Disposition: form-data; name=\"doc\"; filename=\"a.txt\"\u{d}\nContent-Type: text/plain\u{d}\n\u{d}\nhello\u{d}\n--route-methods-boundary--\u{d}\n", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs/docs", "name=m"),
    ("GET", "/route-methods/kites", "application/json", "{\"name\":", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "GET|HEAD route-methods/kites", "route GET|HEAD route-methods/kites"),
    ("POST", "/route-methods/kites", "application/json", "{\"name\":", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"),
    ("POST", "/route-methods/nowhere", "application/json", "{\"name\":", "", 404, "", "application/json", "no-cache, private", "", "{\n    \"message\": \"The route route-methods/nowhere could not be found.\"\n}"),
    ("POST", "/route-methods/kites", "application/json", "eyJuYW1lIjoi/yJ9", "base64", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"),
    ("POST", "/route-methods/kites", "application/json", "{\"name\":\"\\ud800\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"),
    ("POST", "/route-methods/kites", "application/json", "{\"name\":\"j\",\"name\":\"k\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"),
    ("POST", "/route-methods/kites", "application/json", "{\"name\":\"j\",\"d\":[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"),
    ("POST", "/route-methods/kites", "application/json", "{\"name\":\"j\",\"d\":[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"),
    ("POST", "/route-methods/kites", "application/json", "{\"name\":\"j\",\"a\":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"),
    ("POST", "/route-methods/kites?&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/kites", "route POST route-methods/kites"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "eyJuYW1lIjoi/yJ9", "base64", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"\\ud800\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"j\",\"name\":\"k\"}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=k"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"j\",\"d\":[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=j"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"j\",\"d\":[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
    ("POST", "/route-methods/skiffs?name=q", "application/json", "{\"name\":\"j\",\"a\":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]}", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=j"),
    ("POST", "/route-methods/skiffs?name=q&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&&", "", "", "", 200, "", "text/html; charset=utf-8", "no-cache, private", "POST route-methods/skiffs", "name=q"),
];

/// The application as `main` builds it, with `APP_DEBUG` off.
fn route_methods_app() -> laravel::Application {
    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("COGNATE_BRIDGE_URL", "http://127.0.0.1:9"),
            ("QUEUE_CONNECTION", "sync"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
        ])
        .create()
}

/// A file input left empty is missing. A repeated or ambiguous upload
/// must not reach the handler, but a text-only route still reads its text.
#[laravel::test(app = route_methods_app)]
async fn upload_names_are_checked_only_on_file_routes(app: laravel::Application) {
    let part = |key: &str, filename: &str, data: &str| {
        format!("--X\r\nContent-Disposition: form-data; name=\"{key}\"; filename=\"{filename}\"\r\nContent-Type: text/plain\r\n\r\n{data}\r\n")
    };
    let first = part("doc", "first.txt", "first");
    for (file, want) in [
        (first.clone(), 200),
        (part("doc", "", ""), 422),
        (part("doc", "", "ignored"), 422),
        (part(" doc", "first.txt", "first"), 501),
        (part("doc[", "first.txt", "first"), 501),
        (first + &part("doc", "second.txt", "second"), 501),
    ] {
        let body = format!("--X\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\nready\r\n{file}--X--\r\n");
        for (path, code) in [("/route-methods/skiffs/docs", want), ("/route-methods/skiffs", 200)] {
            let response = app.request(laravel::axum::http::Method::POST, path)
                .header("accept", "application/json")
                .header("content-type", "multipart/form-data; boundary=X")
                .body(body.clone()).await;
            assert_eq!(response.status().as_u16(), code, "{path}: {file}");
            if code == 200 {
                assert_eq!(response.text(), "name=ready");
            }
        }
    }
}

/// The app answers each request of the table as PHP does (status, `Allow`, `Content-Type`,
/// `Cache-Control`, the body byte for byte; no body for `HEAD`), and a request PHP routed answers
/// the same again as the connector sends it (`X-Cognate-Route` naming the route that answered),
/// whose route check must find that route. A route of `ROUTE_METHODS_NOT_HERE` answers 501 (the
/// connector keeps it on PHP, so it never names it), and so does a request of `ROUTE_METHODS_501`,
/// which must be a request of the table. Every difference is listed.
#[laravel::test(app = route_methods_app)]
async fn the_routes_answer_as_php(app: laravel::Application) {
    let mut wrong: Vec<String> = Vec::new();
    for request in ROUTE_METHODS_501 {
        if !ROUTE_METHODS_CASES.iter().any(|c| (c.0, c.1, c.2, c.3) == *request) {
            wrong.push(format!("{request:?}: answered 501 by design, but not a request of the table"));
        }
    }
    for &(method, path, sent_type, sent, sent_encoding, status, allow, content_type, cache_control, route, body) in ROUTE_METHODS_CASES {
        // base64 is the table's only body encoding: any other is refused, never sent as text. Its
        // text must be the canonical base64 of the bytes (padded, no stray bits).
        let sent_bytes: Vec<u8> = match sent_encoding {
            "" => sent.as_bytes().to_vec(),
            "base64" => {
                use base64::Engine as _;
                let engine = base64::engine::general_purpose::STANDARD;
                let bytes = engine
                    .decode(sent)
                    .unwrap_or_else(|e| panic!("{method} {path}: a body that isn't base64: {e}"));
                assert_eq!(engine.encode(&bytes), sent, "{method} {path}: a body that isn't canonical base64");
                bytes
            }
            other => panic!("{method} {path}: body_encoding {other:?}, which this test doesn't know"),
        };
        let not_here = ROUTE_METHODS_NOT_HERE.contains(&route);
        let refused = ROUTE_METHODS_501.contains(&(method, path, sent_type, sent));
        let claims: &[Option<&str>] =
            if route.is_empty() || not_here { &[None] } else { &[None, Some(route)] };
        for &claim in claims {
            let case = format!("{method} {path} (X-Cognate-Route: {claim:?})");
            let mut request = app
                .request(laravel::http::Method::from_bytes(method.as_bytes()).unwrap(), path)
                .header("accept", "application/json");
            if !sent_type.is_empty() {
                request = request.header("content-type", sent_type).body(sent_bytes.clone());
            }
            if let Some(route) = claim {
                request = request.header("x-cognate-route", crate::route_check::route_header(route));
            }
            let response = request.await;
            let got = response.status().as_u16();
            if not_here || refused {
                if got != 501 {
                    wrong.push(format!("{case}: {got}, want 501"));
                }
                continue;
            }
            if got != status {
                wrong.push(format!("{case}: {got}, want {status}"));
                continue;
            }
            for (header, want) in [("allow", allow), ("content-type", content_type), ("cache-control", cache_control)] {
                let value = response.header(header).unwrap_or("");
                if value != want {
                    wrong.push(format!("{case}: {header} {value:?}, want {want:?}"));
                }
            }
            if method != "HEAD" && response.text() != body {
                wrong.push(format!("{case}: body {:?}, want {body:?}", response.text()));
            }
        }
    }
    assert!(wrong.is_empty(), "{} differences:\n{}", wrong.len(), wrong.join("\n"));
}
