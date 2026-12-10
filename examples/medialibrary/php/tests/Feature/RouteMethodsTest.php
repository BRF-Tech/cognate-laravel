<?php

namespace Tests\Feature;

use Illuminate\Http\Request;
use Illuminate\Http\UploadedFile;
use Illuminate\Routing\Controller;
use Illuminate\Routing\ResourceRegistrar;
use Illuminate\Support\Facades\Route;
use Tests\TestCase;

/**
 * The shared route methods (php/tests/fixtures/route-methods.json): which route the installed
 * Laravel answers a request with where routes on more and less specific paths take different
 * methods or have `where()` constraints. `RouteCollection::match` takes the routes of the
 * request's method first (`get($request->getMethod())`), then the first of them, in registration
 * order, whose compiled regex matches (`matchAgainstRoutes`): a request that a more specific route
 * doesn't take (another method, or its constraint fails) goes on to a less specific route that
 * does. Only when none of the method's routes matches does `checkForAlternateVerbs` list the
 * methods of the routes that match the path (a 405, or an `OPTIONS` request's 200), or find none
 * (a 404). Errors are rendered with `APP_DEBUG` off, as JSON. Both targets' generated apps carry
 * the same table: the generator's `routes-app` fixture registers these routes, and its Rust boot
 * test and Go `main_test.go` send these requests in-process.
 *
 * A request may carry a body: `answer()` gives the app the input PHP's SAPI and Symfony's
 * `Request::createFromGlobals()` make of it (`sapiInput()`), and the case records the body as sent.
 *
 * COGNATE_ROUTE_METHODS_WRITE=1 writes the table instead of comparing. Write it on Laravel 13 in a
 * fresh app, then check it on Laravel 12 and 13, each in a fresh app, and on PHP 8.3 and 8.4: what
 * an `int` parameter gets from the text of the path is PHP's own coercion.
 */
class RouteMethodsTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/route-methods.json';

    private const PREFIX = 'route-methods/';

    /** The format this test writes and reads; it refuses a table of any other. */
    private const FORMAT = 'cognate.route-methods/2';

    /** A multipart body's boundary in the requests. */
    private const BOUNDARY = 'route-methods-boundary';

    /**
     * The requests, all with `Accept: application/json`: [method, path], or [method, path,
     * Content-Type, body] for one with a body (a multipart body with BOUNDARY, lines ending in CRLF).
     */
    private const REQUESTS = [
        // A literal route before a parameter route of another method.
        ['GET', '/route-methods/quills/new'],
        ['HEAD', '/route-methods/quills/new'],
        ['POST', '/route-methods/quills/new'],
        ['GET', '/route-methods/quills/7'],
        ['DELETE', '/route-methods/quills/new'],
        ['OPTIONS', '/route-methods/quills/new'],
        ['POST', '/route-methods/quills/7'],
        // A resource: `create` before `show`, `update` and `destroy`.
        ['GET', '/route-methods/kites'],
        ['POST', '/route-methods/kites'],
        ['GET', '/route-methods/kites/create'],
        ['HEAD', '/route-methods/kites/create'],
        ['PUT', '/route-methods/kites/create'],
        ['PATCH', '/route-methods/kites/create'],
        ['DELETE', '/route-methods/kites/create'],
        ['POST', '/route-methods/kites/create'],
        ['GET', '/route-methods/kites/5'],
        ['PUT', '/route-methods/kites/5'],
        ['GET', '/route-methods/kites/5/edit'],
        // A literal route before a constrained parameter route of another method.
        ['GET', '/route-methods/spools/new'],
        ['POST', '/route-methods/spools/new'],
        ['GET', '/route-methods/spools/5'],
        ['GET', '/route-methods/spools/abc'],
        ['POST', '/route-methods/spools/5'],
        ['OPTIONS', '/route-methods/spools/5'],
        ['POST', '/route-methods/spools/abc'],
        ['OPTIONS', '/route-methods/spools/abc'],
        // A more specific route whose constraint fails, before a less specific route.
        ['GET', '/route-methods/reels/5/wind'],
        ['GET', '/route-methods/reels/abc/wind'],
        ['GET', '/route-methods/reels/abc/coil'],
        ['POST', '/route-methods/reels/abc/wind'],
        // Two constrained routes, neither of which matches the path.
        ['GET', '/route-methods/hooks/5/tie'],
        ['GET', '/route-methods/hooks/abc/7'],
        ['GET', '/route-methods/hooks/abc/tie'],
        ['POST', '/route-methods/hooks/abc/tie'],
        // A literal route before an optional parameter route of another method.
        ['GET', '/route-methods/maps/new'],
        ['POST', '/route-methods/maps/new'],
        ['GET', '/route-methods/maps/x'],
        ['GET', '/route-methods/maps'],
        // A `\d` constraint: Laravel compiles route regexes with the u modifier, under which PCRE's
        // `\d` takes any Unicode digit (ARABIC-INDIC DIGIT THREE here), not a letter.
        ['GET', '/route-methods/tags/7'],
        ['GET', '/route-methods/tags/%D9%A3'],
        ['GET', '/route-methods/tags/%C3%A9'],
        ['POST', '/route-methods/tags/7'],
        // A `.*` constraint: the s modifier lets `.` take a newline; the value spans segments.
        ['GET', '/route-methods/notes/a%0Ab'],
        ['GET', '/route-methods/notes/a/b'],
        // A global Route::pattern() constraint.
        ['GET', '/route-methods/pins/5'],
        ['GET', '/route-methods/pins/abc'],
        ['POST', '/route-methods/pins/abc'],
        // Anchors in a constraint: Symfony strips one leading `^` and one trailing `$`
        // (`Route::sanitizeRequirement`); an anchor left reads the whole path in the compiled
        // regex, so `^new` never matches the parameter and the next route takes the path.
        ['GET', '/route-methods/anchors/7'],
        ['GET', '/route-methods/anchors/new'],
        // A trailing `$` stripped where text follows the parameter in its segment.
        ['GET', '/route-methods/plies/ab-cd'],
        // Optional parameters left out: the handler gets the route's default (`defaults()`), or
        // else nothing for that parameter, and PHP gives it the parameter's own default.
        ['GET', '/route-methods/kinds'],
        ['GET', '/route-methods/kinds/x'],
        ['GET', '/route-methods/pages'],
        ['GET', '/route-methods/pages/3'],
        ['GET', '/route-methods/shelves'],
        ['GET', '/route-methods/shelves/low'],
        ['GET', '/route-methods/trails'],
        ['GET', '/route-methods/trails/a'],
        ['GET', '/route-methods/trails/a/b'],
        ['GET', '/route-methods/docks/1'],
        ['GET', '/route-methods/docks/1/2'],
        ['GET', '/route-methods/lanes'],
        ['GET', '/route-methods/lanes/5'],
        ['GET', '/route-methods/lanes/abc'],
        ['GET', '/route-methods/badges'],
        ['GET', '/route-methods/badges/x'],
        ['GET', '/route-methods/charts'],
        ['GET', '/route-methods/seas'],
        ['GET', '/route-methods/seas/x'],
        // An `int` handler parameter given the text of the path: tallies' handler, with a literal
        // route of another method on tallies/new; pages' (`int $page = 1`) and buoys' (`?int`) on
        // an optional parameter; a closure's (sums); one in a file with strict types (stricts).
        ['GET', '/route-methods/tallies/7'],
        ['GET', '/route-methods/tallies/007'],
        ['GET', '/route-methods/tallies/00000000000000000000007'],
        ['GET', '/route-methods/tallies/+7'],
        ['GET', '/route-methods/tallies/-7'],
        ['GET', '/route-methods/tallies/-0'],
        ['GET', '/route-methods/tallies/%207'],
        ['GET', '/route-methods/tallies/7%20'],
        ['GET', '/route-methods/tallies/%097'],
        ['GET', '/route-methods/tallies/7%0A'],
        ['GET', '/route-methods/tallies/%20'],
        ['GET', '/route-methods/tallies/1.0'],
        ['GET', '/route-methods/tallies/1.5'],
        ['GET', '/route-methods/tallies/-1.5'],
        ['GET', '/route-methods/tallies/.5'],
        ['GET', '/route-methods/tallies/1e3'],
        ['GET', '/route-methods/tallies/1E3'],
        ['GET', '/route-methods/tallies/1e100'],
        ['GET', '/route-methods/tallies/9223372036854775807'],
        ['GET', '/route-methods/tallies/9223372036854775808'],
        ['GET', '/route-methods/tallies/-9223372036854775808'],
        ['GET', '/route-methods/tallies/-9223372036854775809'],
        ['GET', '/route-methods/tallies/7abc'],
        ['GET', '/route-methods/tallies/abc'],
        ['GET', '/route-methods/tallies/0x1A'],
        ['GET', '/route-methods/tallies/1_000'],
        ['GET', '/route-methods/tallies/%D9%A3'],
        ['GET', '/route-methods/tallies/new'],
        ['POST', '/route-methods/tallies/new'],
        ['GET', '/route-methods/pages/abc'],
        ['GET', '/route-methods/pages/1.5'],
        ['GET', '/route-methods/pages/%207'],
        ['GET', '/route-methods/buoys'],
        ['GET', '/route-methods/buoys/7'],
        ['GET', '/route-methods/buoys/abc'],
        ['GET', '/route-methods/buoys/1.5'],
        ['GET', '/route-methods/sums/7'],
        ['GET', '/route-methods/sums/abc'],
        ['GET', '/route-methods/sums/1.5'],
        ['GET', '/route-methods/sums/7abc'],
        ['GET', '/route-methods/stricts/7'],
        ['GET', '/route-methods/stricts/abc'],
        ['GET', '/route-methods/stricts/1.5'],
        ['GET', '/route-methods/stricts/%207'],
        // An int parameter's coercion (at the call) before the body's validate().
        ['GET', '/route-methods/rafts/abc'],
        ['GET', '/route-methods/rafts/abc?name=x'],
        ['GET', '/route-methods/rafts/7'],
        ['GET', '/route-methods/rafts/1.5'],
        // A body, validated: what PHP's SAPI and createFromGlobals() read from it (sapiInput()). A
        // form or JSON body on a POST or a PUT, and a JSON body on a GET (Laravel's isJson() reads
        // it on any method).
        ['POST', '/route-methods/skiffs', 'application/x-www-form-urlencoded', 'name=b'],
        ['POST', '/route-methods/skiffs', 'application/x-www-form-urlencoded', 'name=%20b%20'],
        ['POST', '/route-methods/skiffs', 'application/x-www-form-urlencoded', 'other=1'],
        ['POST', '/route-methods/skiffs', 'application/json', '{"name":"j"}'],
        ['POST', '/route-methods/skiffs', 'application/json', '{"name":""}'],
        ['POST', '/route-methods/skiffs'],
        ['PUT', '/route-methods/skiffs', 'application/x-www-form-urlencoded', 'name=b'],
        ['GET', '/route-methods/rafts/7', 'application/json', '{"name":"j"}'],
        // PHP's input(): the input source, then the query's keys it lacks (getInputSource()->all()
        // + query->all(), the body's key winning). A GET's source is the query, so its form body
        // is never read. A JSON body gives its object's keys; one that is a list, a scalar, null,
        // empty, blank or not JSON at all gives no `name` ((array) json_decode()), so the query's is
        // validated. A multipart body on a POST gives its text fields, and its file the docs route
        // validates.
        ['GET', '/route-methods/rafts/7?name=x'],
        ['GET', '/route-methods/rafts/1.5?name=x'],
        ['GET', '/route-methods/rafts/7', 'application/x-www-form-urlencoded', 'name=b'],
        ['GET', '/route-methods/rafts/7?name=x', 'application/x-www-form-urlencoded', 'name=b'],
        ['POST', '/route-methods/skiffs?name=q', 'application/json', '{"name":"j"}'],
        ['POST', '/route-methods/skiffs?name=q', 'application/json', '[]'],
        ['POST', '/route-methods/skiffs?name=q', 'application/json', 'null'],
        ['POST', '/route-methods/skiffs?name=q', 'application/json', ''],
        ['POST', '/route-methods/skiffs?name=q', 'application/json', ' '],
        ['POST', '/route-methods/skiffs?name=q', 'application/json', '["j"]'],
        ['POST', '/route-methods/skiffs?name=q', 'application/json', '"j"'],
        ['POST', '/route-methods/skiffs?name=q', 'application/json', '{"name":'],
        ['POST', '/route-methods/skiffs', 'application/json', '[]'],
        ['POST', '/route-methods/skiffs', 'application/json', 'null'],
        // isJson() takes any type with `/json` or `+json` in it, so a `text/json` body is JSON.
        ['POST', '/route-methods/skiffs', 'text/json', '{"name":"j"}'],
        ['POST', '/route-methods/skiffs', 'multipart/form-data; boundary='.self::BOUNDARY, '--'.self::BOUNDARY."\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\nm\r\n--".self::BOUNDARY."--\r\n"],
        ['POST', '/route-methods/skiffs?name=q', 'multipart/form-data; boundary='.self::BOUNDARY, '--'.self::BOUNDARY."\r\nContent-Disposition: form-data; name=\"other\"\r\n\r\n1\r\n--".self::BOUNDARY."--\r\n"],
        ['POST', '/route-methods/skiffs/docs', 'multipart/form-data; boundary='.self::BOUNDARY, '--'.self::BOUNDARY."\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\nm\r\n--".self::BOUNDARY."\r\nContent-Disposition: form-data; name=\"doc\"; filename=\"a.txt\"\r\nContent-Type: text/plain\r\n\r\nhello\r\n--".self::BOUNDARY."--\r\n"],
        // A body PHP never reads: on a route whose handler reads no input, and on no route.
        ['GET', '/route-methods/kites', 'application/json', '{"name":'],
        ['POST', '/route-methods/kites', 'application/json', '{"name":'],
        ['POST', '/route-methods/nowhere', 'application/json', '{"name":'],
    ];

    /**
     * The bodies Laravel Go v0.2.0's input parser refuses (its router parses every request's body
     * before the route's handler), each on a route whose handler reads no input (kites) and on one
     * that validates its input (skiffs, with `name` in the query too): JSON that isn't UTF-8 text
     * (sent as is, base64 in the table), a lone surrogate escape, a key twice, nesting 65 and 513
     * deep (json_decode()'s limit is 512), more than 1000 fields, and a query of 1000 empty pairs,
     * which are no input to PHP. PHP reads a JSON body json_decode() refuses as no input.
     *
     * @return list<array{0: string, 1: string, 2?: string, 3?: string}>
     */
    private static function parserRequests(): array
    {
        $nested = fn (int $depth): string => '{"name":"j","d":'.str_repeat('[', $depth - 1).str_repeat(']', $depth - 1).'}';
        $bodies = [
            '{"name":"'.chr(0xFF).'"}',
            '{"name":"'.chr(92).'ud800"}',
            '{"name":"j","name":"k"}',
            $nested(65),
            $nested(513),
            '{"name":"j","a":['.implode(',', array_fill(0, 1000, '0')).']}',
        ];
        $requests = [];
        foreach (['/route-methods/kites', '/route-methods/skiffs?name=q'] as $path) {
            foreach ($bodies as $body) {
                $requests[] = ['POST', $path, 'application/json', $body];
            }
            $requests[] = ['POST', $path.(str_contains($path, '?') ? '' : '?').str_repeat('&', 1000)];
        }

        return $requests;
    }

    protected function setUp(): void
    {
        parent::setUp();

        config(['app.debug' => false]);
        $answer = static fn () => self::answerOf(request()->route());
        Route::post(self::PREFIX.'quills/new', $answer);
        Route::get(self::PREFIX.'quills/{quill}', $answer);
        Route::resource(self::PREFIX.'kites', RouteMethodsKiteController::class);
        Route::post(self::PREFIX.'spools/new', $answer);
        Route::get(self::PREFIX.'spools/{spool}', $answer)->where('spool', '[0-9]+');
        Route::get(self::PREFIX.'reels/{reel}/wind', $answer)->where('reel', '[0-9]+');
        Route::get(self::PREFIX.'reels/{reel}/{step}', $answer);
        Route::get(self::PREFIX.'hooks/{hook}/tie', $answer)->where('hook', '[0-9]+');
        Route::get(self::PREFIX.'hooks/{hook}/{knot}', $answer)->where('knot', '[0-9]+');
        Route::post(self::PREFIX.'maps/new', $answer);
        Route::get(self::PREFIX.'maps/{map?}', $answer);
        Route::get(self::PREFIX.'tags/{tag}', $answer)->where('tag', '\d+');
        Route::get(self::PREFIX.'notes/{note}', $answer)->where('note', '.*');
        Route::pattern('pin', '[0-9]+');
        Route::get(self::PREFIX.'pins/{pin}', $answer);
        Route::get(self::PREFIX.'anchors/{anchor}', $answer)->where('anchor', '^\d+$|^new$');
        Route::get(self::PREFIX.'anchors/{word}', $answer);
        Route::get(self::PREFIX.'plies/{ply}-{fold}', $answer)->where('ply', '[a-z]+$');
        $defaults = RouteMethodsDefaultsController::class;
        Route::get(self::PREFIX.'kinds/{kind?}', [$defaults, 'kind']);
        Route::get(self::PREFIX.'pages/{page?}', [$defaults, 'page']);
        Route::get(self::PREFIX.'shelves/{shelf?}', [$defaults, 'shelf'])->defaults('shelf', 'top');
        Route::get(self::PREFIX.'trails/{from?}/{to?}', [$defaults, 'trail']);
        Route::get(self::PREFIX.'docks/{dock}/{berth?}', [$defaults, 'dock']);
        Route::get(self::PREFIX.'lanes/{lane?}', [$defaults, 'lane'])->where('lane', '[0-9]+');
        Route::get(self::PREFIX.'badges/{badge?}', [$defaults, 'badge']);
        Route::get(self::PREFIX.'charts/{map?}', [$defaults, 'chart']);
        Route::get(self::PREFIX.'seas/{map?}', [$defaults, 'chart'])->defaults('map', 'sea');
        Route::post(self::PREFIX.'tallies/new', $answer);
        Route::get(self::PREFIX.'tallies/{tally}', [$defaults, 'tally']);
        Route::get(self::PREFIX.'buoys/{buoy?}', [$defaults, 'buoy']);
        Route::get(self::PREFIX.'sums/{sum}', fn (int $sum) => 'route GET|HEAD route-methods/sums/{sum} sum='.$sum);
        Route::get(self::PREFIX.'stricts/{strict}', [RouteMethodsStrictController::class, 'show']);
        Route::get(self::PREFIX.'rafts/{raft}', [RouteMethodsRaftController::class, 'show']);
        $skiffs = RouteMethodsSkiffController::class;
        Route::post(self::PREFIX.'skiffs', [$skiffs, 'store']);
        Route::put(self::PREFIX.'skiffs', [$skiffs, 'store']);
        Route::post(self::PREFIX.'skiffs/docs', [$skiffs, 'attach']);
    }

    /**
     * A route's answer: "route", its ID as the connector names it (its methods joined by `|`, a
     * space, its URI), then each of its parameters as " name=value" (an absent one's value is
     * empty).
     */
    public static function answerOf(\Illuminate\Routing\Route $route): string
    {
        $answer = 'route '.self::idOf($route);
        foreach ($route->parameterNames() as $name) {
            $answer .= ' '.$name.'='.$route->parameter($name);
        }

        return $answer;
    }

    private static function idOf(\Illuminate\Routing\Route $route): string
    {
        return implode('|', $route->methods()).' '.$route->uri();
    }

    public function test_the_routes_answer_each_request_as_the_table_says(): void
    {
        $major = (int) explode('.', app()->version())[0];
        $this->assertContains($major, [12, 13]);
        // Route::resource registers its routes in this order (index, create, store, show, edit,
        // update, destroy): `create` comes before `show`, `update` and `destroy`.
        $this->assertSame(
            ['index', 'create', 'store', 'show', 'edit', 'update', 'destroy'],
            (fn () => $this->resourceDefaults)->call(app(ResourceRegistrar::class)),
        );
        $routes = [];
        foreach (app('router')->getRoutes()->getRoutes() as $route) {
            if (str_starts_with($route->uri(), self::PREFIX)) {
                $routes[] = ['methods' => $route->methods(), 'uri' => $route->uri(), 'name' => $route->getName(), 'wheres' => (object) $route->wheres, 'defaults' => (object) $route->defaults];
            }
        }
        $cases = [];
        foreach ([...self::REQUESTS, ...self::parserRequests()] as $request) {
            $cases[] = $this->answer(...$request);
        }

        if (getenv('COGNATE_ROUTE_METHODS_WRITE') === '1') {
            $table = [
                'format' => self::FORMAT,
                'about' => 'Which route Laravel answers a request with where routes on more and less specific paths take different methods or have where() constraints: RouteCollection::match takes the routes of the request\'s method first, then the first of them, in registration order, whose regex matches, so a request a more specific route doesn\'t take (another method, or a failing constraint) goes on to a less specific route that does; only when none of the method\'s routes matches does checkForAlternateVerbs list the methods of the routes matching the path (405, or an OPTIONS request\'s 200 with Allow joined by \',\') or find none (404). The tags, notes and pins routes check how a constraint is compiled: \\d under the u modifier against a non-ASCII digit, .* under the s modifier against a newline, and a global Route::pattern() (a where() on every route registered after it). The anchors and plies routes check what Route::sanitizeRequirement leaves of a constraint: it strips one leading ^ (or \\A) and one trailing $ (or \\z), and an anchor left reads the whole path in the compiled regex, not the parameter. The kinds, pages, shelves, trails, docks, lanes and badges routes check optional parameters left out: the handler gets the route\'s default (defaults()), or else no value for that parameter, and then the PHP parameter\'s own default. The charts and seas routes share one action, and only seas has a route default. The tallies, pages, buoys, sums, stricts and rafts routes check what an int handler parameter gets from the text of the path: tallies with a literal route of another method on tallies/new, pages (int $page = 1) and buoys (?int) on an optional parameter, sums a closure, stricts a controller in a file with declare(strict_types=1), and rafts a handler that validates its input (the query) in its first statement, so the coercion at the call comes before validate()\'s 422; that is PHP\'s own coercion, so `produced` names the PHP version that wrote the table, and the table is checked on PHP 8.3 and 8.4. `routes` are registered in this order (the kites routes by Route::resource), with their where() constraints and defaults; each route answers with "route", its ID (its methods joined by |, a space, its URI) and each of its parameters as " name=value" (empty when absent), except the routes of RouteMethodsDefaultsController, RouteMethodsStrictController, RouteMethodsRaftController and RouteMethodsSkiffController and the sums closure, which answer with the values their handlers get. The skiffs routes validate a request body: the app gets the input PHP\'s SAPI and Symfony\'s Request::createFromGlobals() make of it (a POST\'s form or multipart body, its files as uploads; a PUT\'s form body, read when its Content-Type starts with application/x-www-form-urlencoded; no other body), and Laravel reads a JSON body itself on any method (isJson()), as the rafts case with a JSON body shows. Each case is a request with Accept: application/json (a case with `request` also sends that Content-Type and body; a multipart body\'s lines end in CRLF; a body that isn\'t UTF-8 text is base64 there, with body_encoding base64, the only encoding a reader takes) and the answer: status, Allow (null: none), Content-Type, Cache-Control, the route that answered (its ID; null: none) and the body (an error as JSON, with APP_DEBUG off). Written and checked by examples/medialibrary/php/tests/Feature/RouteMethodsTest.php; the Rust and Go apps generated from crates/cognate-gen/tests/fixtures/routes-app carry the same table.',
                'produced' => ['laravel'.$major => app()->version(), 'php' => PHP_VERSION],
                'routes' => $routes,
                'cases' => $cases,
            ];
            file_put_contents(self::TABLE, json_encode($table, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
            $this->markTestSkipped("wrote the Laravel $major answers of ".realpath(self::TABLE));
        }

        $table = json_decode((string) file_get_contents(self::TABLE), true);
        $this->assertSame(self::FORMAT, $table['format']);
        $this->assertSame(json_decode(json_encode($routes), true), $table['routes']);
        foreach ($table['cases'] as $case) {
            // base64 is the only body encoding: any other is refused, never sent as text.
            $this->assertContains($case['request']['body_encoding'] ?? null, [null, 'base64'], $case['method'].' '.$case['path']);
        }
        $this->assertSame($table['cases'], $cases);
    }

    /** Whether a route's handler answers with the values its parameters get, not answerOf(). */
    private static function answersWithItsValues(\Illuminate\Routing\Route $route): bool
    {
        return in_array($route->getControllerClass(), [RouteMethodsDefaultsController::class, RouteMethodsStrictController::class, RouteMethodsRaftController::class, RouteMethodsSkiffController::class], true)
            || $route->uri() === self::PREFIX.'sums/{sum}';
    }

    /**
     * What PHP's SAPI and Symfony's `Request::createFromGlobals()` (symfony/http-foundation 7.4,
     * Request.php:298-324) make of a request body, as the test client's parameters, files and
     * content: a POST's form body fills `$_POST`, and a multipart one `$_POST` and `$_FILES` (the
     * SAPI reads its media type in any case) and has no `php://input`; a PUT, PATCH or DELETE body
     * is parsed when its Content-Type starts with `application/x-www-form-urlencoded`, in that case
     * (PHP 8.3; PHP 8.4's `request_parse_body()` parses that type too); any other body leaves the
     * request bag empty. Laravel reads a JSON body itself (`createFromBase()`, `isJson()`). The
     * table has only bodies PHP 8.3 and 8.4 read alike.
     *
     * @return array{0: array<string, mixed>, 1: array<string, \Illuminate\Http\UploadedFile>, 2: ?string}
     */
    private static function sapiInput(string $method, string $contentType, string $body): array
    {
        $type = strtolower(trim(explode(';', $contentType)[0]));
        if ($method === 'POST' && $type === 'multipart/form-data') {
            return [...self::multipart($body), null];
        }
        $form = $method === 'POST'
            ? $type === 'application/x-www-form-urlencoded'
            : in_array($method, ['PUT', 'PATCH', 'DELETE'], true) && str_starts_with($contentType, 'application/x-www-form-urlencoded');
        $parameters = [];
        if ($form) {
            parse_str($body, $parameters);
        }

        return [$parameters, [], $body];
    }

    /**
     * A multipart body's (BOUNDARY) text fields, named as `parse_str()` names them (as the SAPI
     * does), and its files, each an upload of its part's bytes; a file's name has no brackets.
     *
     * @return array{0: array<string, mixed>, 1: array<string, \Illuminate\Http\UploadedFile>}
     */
    private static function multipart(string $body): array
    {
        $fields = [];
        $files = [];
        foreach (explode('--'.self::BOUNDARY, $body) as $part) {
            if (! str_starts_with($part, "\r\n") || ! str_contains($part, "\r\n\r\n")) {
                continue;
            }
            [$head, $value] = explode("\r\n\r\n", substr($part, 2), 2);
            $value = substr($value, 0, -2);
            preg_match('/ name="([^"]*)"/', $head, $name);
            if (preg_match('/ filename="([^"]*)"/', $head, $file)) {
                self::assertStringNotContainsString('[', $name[1]);
                $files[$name[1]] = UploadedFile::fake()->createWithContent($file[1], $value);
            } else {
                $fields[] = urlencode($name[1]).'='.urlencode($value);
            }
        }
        parse_str(implode('&', $fields), $parameters);

        return [$parameters, $files];
    }

    /**
     * One request through the app's HTTP kernel, as a case of the table.
     *
     * @return array<string, mixed>
     */
    private function answer(string $method, string $path, ?string $contentType = null, ?string $sent = null): array
    {
        $server = ['HTTP_ACCEPT' => 'application/json'];
        [$parameters, $files, $content] = [[], [], null];
        if ($contentType !== null) {
            $server['CONTENT_TYPE'] = $contentType;
            [$parameters, $files, $content] = self::sapiInput($method, $contentType, (string) $sent);
        }
        $router = app('router');
        // The route that answers this request, and no earlier one.
        (fn () => $this->current = null)->call($router);
        $response = $this->call($method, $path, $parameters, [], $files, $server, $content)->baseResponse;
        $route = $router->current();
        // An OPTIONS request's 200 comes from a route the router makes up (getRouteForMethods).
        if ($route !== null && ! in_array($route, $router->getRoutes()->getRoutes(), true)) {
            $route = null;
        }
        $body = (string) $response->getContent();
        if ($route !== null && $method !== 'HEAD' && ! self::answersWithItsValues($route)) {
            $this->assertSame(self::answerOf($route), $body, "$method $path");
        }

        $case = ['method' => $method, 'path' => $path];
        if ($contentType !== null) {
            // A body that isn't UTF-8 text can't be a JSON string: base64, with its encoding.
            $case['request'] = preg_match('//u', (string) $sent) === 1
                ? ['content_type' => $contentType, 'body' => $sent]
                : ['content_type' => $contentType, 'body' => base64_encode((string) $sent), 'body_encoding' => 'base64'];
        }

        return $case + [
            'status' => $response->getStatusCode(),
            'allow' => $response->headers->get('Allow'),
            'content_type' => $response->headers->get('Content-Type'),
            'cache_control' => $response->headers->get('Cache-Control'),
            'route' => $route === null ? null : self::idOf($route),
            'body' => $body,
        ];
    }
}

/**
 * The optional and `int` parameter routes' controller: each action answers with its route's ID and
 * the values its parameters get. The routes-app fixture's DefaultsController has the same methods.
 */
class RouteMethodsDefaultsController extends Controller
{
    public function kind(string $kind = 'all'): string
    {
        return 'route GET|HEAD route-methods/kinds/{kind?} kind='.$kind;
    }

    public function page(int $page = 1): string
    {
        return 'route GET|HEAD route-methods/pages/{page?} page='.$page;
    }

    public function shelf(?string $shelf = null): string
    {
        return 'route GET|HEAD route-methods/shelves/{shelf?} shelf='.$shelf;
    }

    public function trail(?string $from = null, ?string $to = null): string
    {
        return 'route GET|HEAD route-methods/trails/{from?}/{to?} from='.$from.' to='.$to;
    }

    public function dock(string $dock, ?string $berth = null): string
    {
        return 'route GET|HEAD route-methods/docks/{dock}/{berth?} dock='.$dock.' berth='.$berth;
    }

    public function lane(?string $lane = null): string
    {
        return 'route GET|HEAD route-methods/lanes/{lane?} lane='.$lane;
    }

    public function badge(?string $badge = null): string
    {
        return 'route GET|HEAD route-methods/badges/{badge?} badge='.($badge ?? 'none');
    }

    public function chart(?string $map = null): string
    {
        return 'map='.$map;
    }

    public function tally(int $tally): string
    {
        return 'route GET|HEAD route-methods/tallies/{tally} tally='.$tally;
    }

    public function buoy(?int $buoy = null): string
    {
        return 'route GET|HEAD route-methods/buoys/{buoy?} buoy='.$buoy;
    }
}

/**
 * An `int` parameter's handler that validates its input first, for RouteMethodsTest: PHP
 * coerces `$raft` at the call, so a text it refuses answers its TypeError (a 500) before
 * validate() can answer 422. The routes-app fixture's RaftController has the same method.
 */
class RouteMethodsRaftController extends Controller
{
    public function show(Request $request, int $raft): string
    {
        $data = $request->validate(['name' => 'required|string']);

        return 'route GET|HEAD route-methods/rafts/{raft} raft='.$raft.' name='.$data['name'];
    }
}

/**
 * The handlers that validate a request body, for RouteMethodsTest: each answers with the name it
 * validated. The routes-app fixture's SkiffController has the same methods.
 */
class RouteMethodsSkiffController extends Controller
{
    public function store(Request $request): string
    {
        $data = $request->validate(['name' => 'required|string']);

        return 'name='.$data['name'];
    }

    public function attach(Request $request): string
    {
        $data = $request->validate(['name' => 'required|string', 'doc' => 'required|file']);

        return 'name='.$data['name'];
    }
}

/** The kites resource's controller: each action answers with its route's ID. */
class RouteMethodsKiteController extends Controller
{
    public function index(): string
    {
        return RouteMethodsTest::answerOf(request()->route());
    }

    public function create(): string
    {
        return RouteMethodsTest::answerOf(request()->route());
    }

    public function store(): string
    {
        return RouteMethodsTest::answerOf(request()->route());
    }

    public function show(): string
    {
        return RouteMethodsTest::answerOf(request()->route());
    }

    public function edit(): string
    {
        return RouteMethodsTest::answerOf(request()->route());
    }

    public function update(): string
    {
        return RouteMethodsTest::answerOf(request()->route());
    }

    public function destroy(): string
    {
        return RouteMethodsTest::answerOf(request()->route());
    }
}
