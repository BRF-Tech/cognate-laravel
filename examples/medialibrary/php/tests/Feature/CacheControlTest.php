<?php

namespace Tests\Feature;

use Illuminate\Auth\AuthenticationException;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\Facades\Validator;
use Tests\SymfonyReleases;
use Tests\TestCase;

/**
 * The shared Cache-Control rules (php/tests/fixtures/cache-control.json): the Cache-Control,
 * Pragma and Expires headers the installed Laravel sends, with APP_DEBUG off, for responses whose
 * app set (or didn't set) cache headers. Symfony's ResponseHeaderBag gives every response a
 * Cache-Control (`__construct`, `set`, `computeCacheControlValue`): with no directive of the app's,
 * "no-cache, private", or "private, must-revalidate" when Last-Modified or Expires is set; with
 * the app's directives, them sorted and joined by ", " (`getCacheControlHeader`), plus ", private"
 * unless one is public, private or s-maxage. `Response::prepare` adds Pragma and Expires to a
 * no-cache response for an HTTP/1.0 request, and drops Cache-Control from an attachment for an
 * old Internet Explorer over HTTPS, or makes it "private": the table has both answers
 * (`cache_control`, `cache_control_since`), and the installed symfony/http-foundation decides which
 * one is compared. An error page the exception handler renders
 * (`prepareResponse`) goes through `toIlluminateResponse`, which copies its headers into a new
 * response, the computed Cache-Control among them, as that response's own (`error_page`). Both
 * runtimes' tests carry the same table (Rust: php.rs; Go:
 * php/php_test.go), so this test keeps it PHP's on each major the bridge workflow runs.
 *
 * COGNATE_CACHE_CONTROL_WRITE=1 writes the table instead of comparing, keeping the other releases'
 * answer.
 */
class CacheControlTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/cache-control.json';

    private const LATER = 'Thu, 01 Jan 2099 00:00:00 GMT';

    /**
     * The responses: [name, method, path, the headers the app sets, server variables, Accept,
     * whether the exception handler renders an error page (default false)].
     *
     * @return list<array{0: string, 1: string, 2: string, 3: array<string, string>, 4: array<string, string>, 5: string, 6?: bool}>
     */
    private static function requests(): array
    {
        $headers = [];
        foreach (self::directives() as $i => $value) {
            $headers[] = ['own Cache-Control '.$i, 'GET', '/cache-control/own/'.$i, ['Cache-Control' => $value], [], 'html'];
        }

        return [
            ['a page', 'GET', '/cache-control/page', [], [], 'html'],
            ['JSON', 'GET', '/cache-control/json', [], [], 'json'],
            ['a redirect', 'GET', '/cache-control/redirect', [], [], 'html'],
            ['no content', 'GET', '/cache-control/empty', [], [], 'html'],
            ['a HEAD request', 'HEAD', '/cache-control/page', [], [], 'html'],
            ['a validation error', 'POST', '/cache-control/invalid', [], [], 'json'],
            ['an unauthenticated request', 'GET', '/cache-control/guest', [], [], 'json'],
            ['abort(404), HTML', 'GET', '/cache-control/missing', [], [], 'html', true],
            ...$headers,
            ['Expires', 'GET', '/cache-control/expires', ['Expires' => self::LATER], [], 'html'],
            ['Last-Modified', 'GET', '/cache-control/last-modified', ['Last-Modified' => self::LATER], [], 'html'],
            ['ETag', 'GET', '/cache-control/etag', ['ETag' => '"v1"'], [], 'html'],
            ['max-age and Expires', 'GET', '/cache-control/max-age-expires', ['Cache-Control' => 'max-age=60', 'Expires' => self::LATER], [], 'html'],
            ['a cookie', 'GET', '/cache-control/cookie', [], [], 'html'],
            ['the session cookie', 'GET', '/cache-control/session', [], [], 'html'],
            ['HTTP/1.0', 'GET', '/cache-control/page', [], ['SERVER_PROTOCOL' => 'HTTP/1.0'], 'html'],
            ['HTTP/1.0 with own max-age', 'GET', '/cache-control/own/1', ['Cache-Control' => self::directives()[1]], ['SERVER_PROTOCOL' => 'HTTP/1.0'], 'html'],
            ['HTTP/1.0 with own no-cache', 'GET', '/cache-control/own/5', ['Cache-Control' => self::directives()[5]], ['SERVER_PROTOCOL' => 'HTTP/1.0'], 'html'],
            ['an attachment for MSIE 8 over HTTP', 'GET', '/cache-control/attachment', ['Content-Disposition' => 'attachment; filename=a.txt'], ['HTTP_USER_AGENT' => 'Mozilla/4.0 (compatible; MSIE 8.0; Windows NT 6.1)'], 'html'],
            ['an attachment for MSIE 8 over HTTPS', 'GET', 'https://localhost/cache-control/attachment', ['Content-Disposition' => 'attachment; filename=a.txt'], ['HTTPS' => 'on', 'HTTP_USER_AGENT' => 'Mozilla/4.0 (compatible; MSIE 8.0; Windows NT 6.1)'], 'html'],
            ['an attachment for MSIE 9 over HTTPS', 'GET', 'https://localhost/cache-control/attachment', ['Content-Disposition' => 'attachment; filename=a.txt'], ['HTTPS' => 'on', 'HTTP_USER_AGENT' => 'Mozilla/5.0 (compatible; MSIE 9.0; Windows NT 6.1)'], 'html'],
            ['abort(404), HTML, HTTP/1.0', 'GET', '/cache-control/missing', [], ['SERVER_PROTOCOL' => 'HTTP/1.0'], 'html', true],
            ['abort(404), JSON, HTTP/1.0', 'GET', '/cache-control/missing', [], ['SERVER_PROTOCOL' => 'HTTP/1.0'], 'json'],
        ];
    }

    /**
     * The Cache-Control values an app sets.
     *
     * @return list<string>
     */
    private static function directives(): array
    {
        return [
            'public, max-age=60',
            'max-age=60',
            's-maxage=60',
            'no-store',
            'private',
            'no-cache',
            'public',
            'MAX-AGE=60, Public',
            'must-revalidate, max-age=0',
            'max-age=60, s-maxage=120',
            'no-cache="Set-Cookie", max-age=0',
            '  max-age = 60 ,  no-transform  ',
            'max-age=60, max-age=120',
            '',
        ];
    }

    protected function setUp(): void
    {
        parent::setUp();

        config(['app.debug' => false]);
        Route::get('cache-control/page', static fn () => 'page');
        Route::get('cache-control/json', static fn () => response()->json(['a' => 1]));
        Route::get('cache-control/redirect', static fn () => redirect('/cache-control/page'));
        Route::get('cache-control/empty', static fn () => response()->noContent());
        Route::post('cache-control/invalid', static function () {
            Validator::make([], ['name' => 'required'])->validate();
        });
        Route::get('cache-control/guest', static function () {
            throw new AuthenticationException;
        });
        Route::get('cache-control/missing', static fn () => abort(404));
        foreach (self::directives() as $i => $value) {
            Route::get('cache-control/own/'.$i, static fn () => response('own')->header('Cache-Control', $value));
        }
        Route::get('cache-control/expires', static fn () => response('x')->header('Expires', self::LATER));
        Route::get('cache-control/last-modified', static fn () => response('x')->header('Last-Modified', self::LATER));
        Route::get('cache-control/etag', static fn () => response('x')->header('ETag', '"v1"'));
        Route::get('cache-control/max-age-expires', static fn () => response('x')->header('Cache-Control', 'max-age=60')->header('Expires', self::LATER));
        Route::get('cache-control/cookie', static fn () => response('x')->cookie('taste', 'oat'));
        Route::middleware('web')->get('cache-control/session', static function () {
            session()->put('seen', true);

            return 'session';
        });
        Route::get('cache-control/attachment', static fn () => response('x')->header('Content-Disposition', 'attachment; filename=a.txt'));
    }

    public function test_the_installed_laravel_sends_each_cache_header_as_the_table_says(): void
    {
        $write = getenv('COGNATE_CACHE_CONTROL_WRITE') === '1';
        $since = SymfonyReleases::attachmentStaysPrivate();
        $cases = [];
        foreach (self::requests() as $request) {
            [$name, $method, $path, $sets, $server, $accept] = $request;
            $server['HTTP_ACCEPT'] = $accept === 'json' ? 'application/json' : 'text/html';
            $response = $this->call($method, $path, [], [], [], $server)->baseResponse;
            $cases[] = [
                'name' => $name,
                'method' => $method,
                'path' => $path,
                'sets' => (object) $sets,
                'protocol' => $server['SERVER_PROTOCOL'] ?? 'HTTP/1.1',
                'https' => str_starts_with($path, 'https:'),
                'user_agent' => $server['HTTP_USER_AGENT'] ?? '',
                'error_page' => $request[6] ?? false,
                'status' => $response->getStatusCode(),
                'cache_control' => $response->headers->get('Cache-Control'),
                'pragma' => $response->headers->get('Pragma'),
                'expires' => $response->headers->get('Expires'),
                'sets_cookie' => $response->headers->getCookies() !== [],
            ];
        }

        if ($write) {
            $old = is_file(self::TABLE) ? json_decode((string) file_get_contents(self::TABLE), true) : null;
            $kept = array_column($old['cases'] ?? [], null, 'name');
            foreach ($cases as $i => $case) {
                $was = $kept[$case['name']] ?? null;
                if ($since && $was !== null && $was['cache_control'] !== $case['cache_control']) {
                    $cases[$i]['cache_control'] = $was['cache_control'];
                    $cases[$i]['cache_control_since'] = $case['cache_control'];
                } elseif (! $since && isset($was['cache_control_since'])) {
                    $cases[$i]['cache_control_since'] = $was['cache_control_since'];
                }
            }
            $table = [
                'format' => 'cognate.cache-control/1',
                'about' => 'The Cache-Control, Pragma and Expires headers Laravel sends, with APP_DEBUG off, for responses whose app set (sets) or didn\'t set cache headers. Symfony\'s ResponseHeaderBag (__construct, set, computeCacheControlValue): with no directive of the app\'s, "no-cache, private", or "private, must-revalidate" when Last-Modified or Expires is set; with the app\'s directives, them parsed (HeaderUtils::split and combine: names in lower case, the last value of a repeated name), sorted by name and joined by ", " (getCacheControlHeader, HeaderUtils::quote), plus ", private" unless public, private or s-maxage is one of them. Response::prepare: an HTTP/1.0 request\'s response whose Cache-Control has no-cache also gets "Pragma: no-cache" and "Expires: -1"; an attachment (Content-Disposition) for Internet Explorer before 9 over HTTPS loses its Cache-Control, or has "private" where symfony/http-foundation is 7.4.28, 8.1.16, 8.2.3 or later in those branches (cache_control_since). An error page the exception handler renders (error_page: prepareResponse) goes through toIlluminateResponse, which copies its headers, the computed Cache-Control among them, into a new response as its own, so on HTTP/1.0 it stays no-cache, private. A cookie changes nothing. Written and checked by examples/medialibrary/php/tests/Feature/CacheControlTest.php; the Rust runtime (php.rs) and the Go runtime (php/php_test.go) carry the same table.',
                'produced' => ['laravel' => app()->version()],
                'cases' => $cases,
            ];
            file_put_contents(self::TABLE, json_encode($table, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
            $this->markTestSkipped('wrote '.realpath(self::TABLE));
        }

        $table = json_decode((string) file_get_contents(self::TABLE), true);
        $this->assertCount(count($table['cases']), $cases);
        foreach ($table['cases'] as $i => $case) {
            if (isset($case['cache_control_since'])) {
                $case['cache_control'] = $since ? $case['cache_control_since'] : $case['cache_control'];
                unset($case['cache_control_since']);
            }
            $this->assertSame($case, json_decode(json_encode($cases[$i]), true), json_encode($case));
        }
    }
}
