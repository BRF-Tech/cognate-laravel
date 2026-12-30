<?php

namespace Tests\Feature;

use Illuminate\Support\Facades\Route;
use Tests\SymfonyReleases;
use Tests\TestCase;

/**
 * The shared router errors (php/tests/fixtures/router-errors.json): what the installed Laravel
 * answers when no route matches a request's path (`RouteCollection::match` throws
 * `NotFoundHttpException("The route {path} could not be found.")`), or when routes match the path
 * but none takes the method (`AbstractRouteCollection::checkForAlternateVerbs` lists the methods
 * that do, in `Router::$verbs` order, and `requestMethodNotAllowed` throws
 * `MethodNotAllowedHttpException`, whose `Allow` header joins them with `, `; an `OPTIONS`
 * request gets a `200` with `Allow` joined with `,` instead), rendered by the exception handler
 * with `APP_DEBUG` off, as JSON and as HTML, with the cache headers each answer carries
 * (`Cache-Control`, and `Pragma` and `Expires` for an HTTP/1.0 request). Both runtimes' tests
 * carry the same table (Rust: route_check.rs; Go: php/php_test.go), so this test keeps it PHP's on
 * each major the bridge workflow runs. An HTML page's sha256 is the installed major's: Laravel 12's
 * and 13's `minimal.blade.php` differ, so the 404 page does. The 405 page is Symfony's, which has a
 * viewport line since symfony/error-handler 7.4.28 and 8.1.16 (`symfony_viewport`): the installed
 * version decides which one is compared.
 *
 * COGNATE_ROUTER_ERRORS_WRITE=1 writes the table (the installed versions' page hashes, keeping the
 * others) instead of comparing. Write it on Laravel 13 and on Laravel 12, each in an app
 * whose compiled views and caches are fresh: Blade reuses a compiled view whose source is older.
 */
class RouterErrorsTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/router-errors.json';

    /** The routes the cases run against, in registration order: [methods, uri]. */
    private const ROUTES = [
        [['GET'], 'router-errors/items/{item}'],
        [['POST'], 'router-errors/items/new'],
        [['PUT'], 'router-errors/items/{item}'],
        [['DELETE'], 'router-errors/items/{item}'],
        [['PATCH'], 'router-errors/notes'],
        [['POST'], 'router-errors/notes'],
        [['GET'], 'router-errors/only-get'],
    ];

    /** The requests: [method, path, accept, protocol]. */
    private const REQUESTS = [
        ['GET', '/router-errors/missing', 'json', 'HTTP/1.1'],
        ['GET', '/router-errors/missing', 'html', 'HTTP/1.1'],
        ['POST', '/router-errors/missing', 'json', 'HTTP/1.1'],
        ['GET', '/router-errors/missing/', 'json', 'HTTP/1.1'],
        ['GET', '/router-errors/items', 'json', 'HTTP/1.1'],
        ['GET', '/router-errors/a%20b', 'json', 'HTTP/1.1'],
        ['GET', '/router-errors/caf%C3%A9', 'json', 'HTTP/1.1'],
        ['POST', '/router-errors/items/5', 'json', 'HTTP/1.1'],
        ['POST', '/router-errors/items/5', 'html', 'HTTP/1.1'],
        ['PATCH', '/router-errors/items/new', 'json', 'HTTP/1.1'],
        ['GET', '/router-errors/notes', 'json', 'HTTP/1.1'],
        ['GET', '/router-errors/notes', 'html', 'HTTP/1.1'],
        ['DELETE', '/router-errors/notes', 'json', 'HTTP/1.1'],
        ['HEAD', '/router-errors/notes', 'json', 'HTTP/1.1'],
        ['PUT', '/router-errors/only-get', 'json', 'HTTP/1.1'],
        ['PUT', '/router-errors/only-get', 'html', 'HTTP/1.1'],
        ['OPTIONS', '/router-errors/notes', 'json', 'HTTP/1.1'],
        ['OPTIONS', '/router-errors/items/5', 'html', 'HTTP/1.1'],
        ['GET', '/router-errors/missing', 'json', 'HTTP/1.0'],
        ['GET', '/router-errors/missing', 'html', 'HTTP/1.0'],
        ['GET', '/router-errors/notes', 'json', 'HTTP/1.0'],
        ['GET', '/router-errors/notes', 'html', 'HTTP/1.0'],
        ['OPTIONS', '/router-errors/notes', 'json', 'HTTP/1.0'],
    ];

    protected function setUp(): void
    {
        parent::setUp();

        config(['app.debug' => false]);
        foreach (self::ROUTES as [$methods, $uri]) {
            Route::match($methods, $uri, static fn () => 'route '.$uri);
        }
    }

    public function test_the_router_answers_each_request_as_the_table_says(): void
    {
        $major = (int) explode('.', app()->version())[0];
        $this->assertContains($major, [12, 13], 'the table has the HTML pages of Laravel 12 and 13');
        $column = 'laravel'.$major;
        $write = getenv('COGNATE_ROUTER_ERRORS_WRITE') === '1';
        $old = is_file(self::TABLE) ? json_decode((string) file_get_contents(self::TABLE), true) : null;
        $cases = [];
        foreach (self::REQUESTS as $i => [$method, $path, $accept, $protocol]) {
            $case = $this->answer($method, $path, $accept, $protocol, $column);
            if ($write && isset($case['html_sha256'])) {
                // The other versions' hashes, from the table as it is.
                $kept = $old['cases'][$i] ?? [];
                $same = array_intersect_key($kept, ['method' => 0, 'path' => 0, 'accept' => 0, 'protocol' => 0]) === ['method' => $method, 'path' => $path, 'accept' => $accept, 'protocol' => $protocol];
                $hashes = ['laravel12' => null, 'laravel13' => null];
                if ($same && is_array($kept['html_sha256'] ?? null)) {
                    $hashes = array_merge($hashes, array_intersect_key($kept['html_sha256'], $hashes + ['symfony_viewport' => 0]));
                }
                $case['html_sha256'] = array_merge($hashes, $case['html_sha256']);
            }
            $cases[] = $case;
        }

        if ($write) {
            $produced = array_filter(is_array($old['produced'] ?? null) ? $old['produced'] : [], static fn (string $k) => preg_match('/^laravel1[0-9]$/', $k) === 1, ARRAY_FILTER_USE_KEY);
            $produced[$column] = app()->version();
            ksort($produced);
            $table = [
                'format' => 'cognate.router-errors/1',
                'about' => 'What Laravel answers, with APP_DEBUG off, when no route matches a request\'s path (RouteCollection::match: NotFoundHttpException "The route {path} could not be found.", where {path} is $request->path()) or when routes match the path but none takes the method (AbstractRouteCollection::checkForAlternateVerbs lists the methods that do, in Router::$verbs order; requestMethodNotAllowed throws MethodNotAllowedHttpException "The {method} method is not supported for route {path}. Supported methods: {methods joined with \', \'}.", whose Allow header is the same list; an OPTIONS request gets a 200 with Allow joined with \',\' and an empty body). `routes` are registered in order; each case is a request (`accept` json: Accept application/json, html: text/html; `protocol` the request\'s SERVER_PROTOCOL) and the answer: status, Allow (null: none), Content-Type, the cache headers (Cache-Control, Pragma and Expires; null: none), and the body (JSON: as sent; HTML: its <title>, and its sha256 per Laravel major, as each major renders it: Laravel 12\'s and 13\'s minimal.blade.php differ; symfony_viewport: Symfony\'s page where symfony/error-handler gives it a viewport line, 7.4.28, 8.1.16 and later in those branches). Written and checked by examples/medialibrary/php/tests/Feature/RouterErrorsTest.php; the Rust runtime (route_check.rs) and the Go runtime (php/php_test.go) carry the same table.',
                'produced' => $produced,
                'routes' => array_map(static fn (array $r) => ['methods' => $r[0], 'uri' => $r[1]], self::ROUTES),
                'cases' => $cases,
            ];
            file_put_contents(self::TABLE, json_encode($table, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
            $this->markTestSkipped("wrote the Laravel $major answers of ".realpath(self::TABLE));
        }

        $table = json_decode((string) file_get_contents(self::TABLE), true);
        $this->assertSame(array_map(static fn (array $r) => ['methods' => $r[0], 'uri' => $r[1]], self::ROUTES), $table['routes']);
        $this->assertArrayHasKey($column, $table['produced'], "the table wasn't written on Laravel $major");
        foreach ($table['cases'] as $i => $case) {
            if (isset($case['html_sha256'])) {
                // The installed versions' page.
                $installed = array_key_first($cases[$i]['html_sha256'] ?? [$column => '']);
                $this->assertIsString($case['html_sha256'][$installed] ?? null, json_encode($case));
                $case['html_sha256'] = [$installed => $case['html_sha256'][$installed]];
            }
            $this->assertSame($case, $cases[$i], json_encode($case));
        }
        $this->assertCount(count($table['cases']), $cases);
    }

    /**
     * One request through the app's HTTP kernel, as a case of the table.
     *
     * @return array<string, mixed>
     */
    private function answer(string $method, string $path, string $accept, string $protocol, string $column): array
    {
        $server = [
            'HTTP_ACCEPT' => $accept === 'json' ? 'application/json' : 'text/html',
            'SERVER_PROTOCOL' => $protocol,
        ];
        $response = $this->call($method, $path, [], [], [], $server)->baseResponse;
        $body = (string) $response->getContent();
        $case = [
            'method' => $method,
            'path' => $path,
            'accept' => $accept,
            'protocol' => $protocol,
            'status' => $response->getStatusCode(),
            'allow' => $response->headers->get('Allow'),
            'content_type' => $response->headers->get('Content-Type'),
            'cache_control' => $response->headers->get('Cache-Control'),
            'pragma' => $response->headers->get('Pragma'),
            'expires' => $response->headers->get('Expires'),
        ];
        if ($accept === 'json' || $body === '') {
            $case['body'] = $body;
        } else {
            $case['html_title'] = preg_match('~<title>(.*?)</title>~s', $body, $m) === 1 ? trim($m[1]) : null;
            $symfony = str_starts_with((string) $case['html_title'], 'An Error Occurred: ');
            $case['html_sha256'] = [$symfony && SymfonyReleases::errorPageHasViewport() ? 'symfony_viewport' : $column => hash('sha256', $body)];
        }

        return $case;
    }
}
