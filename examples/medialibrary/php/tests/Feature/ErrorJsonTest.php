<?php

namespace Tests\Feature;

use Illuminate\Auth\AuthenticationException;
use Illuminate\Contracts\Debug\ExceptionHandler;
use Illuminate\Database\Eloquent\ModelNotFoundException;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\Facades\Validator;
use Tests\TestCase;

/**
 * The shared error JSON bodies (php/tests/fixtures/error-json.json): the bytes the installed
 * Laravel's exception handler sends, with `APP_DEBUG` off, for an error a JSON request ends with.
 * `Handler::renderExceptionResponse` sends every HTTP exception (an `abort()`, a model that isn't
 * found after `prepareException`, the router's 404 and 405) and any other error (the production
 * `500`, "Server Error") through `prepareJsonResponse`, which encodes
 * `convertExceptionToArray($e)` with `JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES`: four-space
 * indent, `/` as it is, characters past ASCII as `\uXXXX`. A validation error and an
 * unauthenticated request have their own renders (`invalidJson`, `unauthenticated`), which use
 * `response()->json()` without flags. Every message here has a `/` and, where the request can
 * carry one, a character past ASCII. Both runtimes' tests carry the same table (Rust: errors.rs;
 * Go: php/php_test.go), so this test keeps it PHP's on each major the bridge workflow runs.
 *
 * From 13.50 on Laravel hides the class and the key of a model that isn't found: its body is then "Not Found".
 * The table keeps the older one, and the test asks the installed handler which of the two is its own.
 *
 * COGNATE_ERROR_JSON_WRITE=1 writes the table instead of comparing, on a Laravel before 13.50.
 */
class ErrorJsonTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/error-json.json';

    /** The requests: [name, method, path, how PHP renders the error]. */
    private const REQUESTS = [
        ['abort 403 with a message', 'GET', '/error-json/abort-403', 'prepareJsonResponse'],
        ['abort 404 without a message', 'GET', '/error-json/abort-404', 'prepareJsonResponse'],
        ['abort 418 with quotes and a backslash', 'GET', '/error-json/abort-418', 'prepareJsonResponse'],
        ['abort 500 with a message', 'GET', '/error-json/abort-500', 'prepareJsonResponse'],
        ['abort 503 with a message', 'GET', '/error-json/abort-503', 'prepareJsonResponse'],
        ['a model that is not found', 'GET', '/error-json/model', 'prepareJsonResponse'],
        ['the router 404, an encoded path', 'GET', '/error-json/yok/%C3%BC/x', 'prepareJsonResponse'],
        ['the router 404, a raw UTF-8 path', 'GET', '/error-json/yok/ü/x', 'prepareJsonResponse'],
        ['the router 405, a raw UTF-8 path', 'POST', '/error-json/çay/1', 'prepareJsonResponse'],
        ['the production 500', 'GET', '/error-json/server', 'prepareJsonResponse'],
        ['a validation error', 'POST', '/error-json/validate', 'invalidJson'],
        ['an unauthenticated request', 'GET', '/error-json/guest', 'unauthenticated'],
    ];

    protected function setUp(): void
    {
        parent::setUp();

        config(['app.debug' => false]);
        Route::get('error-json/abort-403', static fn () => abort(403, 'Erişim yok: /yönetim/ayarlar 🫖'));
        Route::get('error-json/abort-404', static fn () => abort(404));
        Route::get('error-json/abort-418', static fn () => abort(418, 'Çay/kahve "demli" \\ ☕'));
        Route::get('error-json/abort-500', static fn () => abort(500, 'İç/hata'));
        Route::get('error-json/abort-503', static fn () => abort(503, 'Bakım/çalışma'));
        Route::get('error-json/model', static function () {
            throw (new ModelNotFoundException)->setModel('App\\Models\\Ürün', ['a/ç']);
        });
        Route::get('error-json/çay/{id}', static fn () => 'çay');
        Route::get('error-json/server', static function () {
            throw new \RuntimeException('gizli/ş');
        });
        Route::post('error-json/validate', static function () {
            Validator::make(['ad/soyad' => ''], ['ad/soyad' => 'required'])->validate();
        });
        Route::get('error-json/guest', static function () {
            throw new AuthenticationException('Oturum/ş açılmadı');
        });
    }

    /** Whether the installed handler takes the message from a model that isn't found, asked with another model. */
    private function hidesMissingModels(): bool
    {
        $handler = app(ExceptionHandler::class);
        $missing = (new ModelNotFoundException)->setModel('App\\Models\\Other', [7]);
        $message = (new \ReflectionMethod($handler, 'prepareException'))->invoke($handler, $missing)->getMessage();
        $this->assertContains($message, ['Not Found', $missing->getMessage()]);

        return $message === 'Not Found';
    }

    public function test_the_exception_handler_sends_each_error_json_body_as_the_table_says(): void
    {
        $write = getenv('COGNATE_ERROR_JSON_WRITE') === '1';
        $hides = $this->hidesMissingModels();
        $cases = [];
        foreach (self::REQUESTS as [$name, $method, $path, $render]) {
            $response = $this->call($method, $path, [], [], [], ['HTTP_ACCEPT' => 'application/json'])->baseResponse;
            $cases[] = [
                'name' => $name,
                'method' => $method,
                'path' => $path,
                'render' => $render,
                'status' => $response->getStatusCode(),
                'allow' => $response->headers->get('Allow'),
                'content_type' => $response->headers->get('Content-Type'),
                'cache_control' => $response->headers->get('Cache-Control'),
                'body' => (string) $response->getContent(),
            ];
        }

        if ($write) {
            $this->assertFalse($hides, 'The table has the answer of a Laravel before 13.50 for a missing model: write it on one.');
            $table = [
                'format' => 'cognate.error-json/1',
                'about' => 'The bytes Laravel\'s exception handler sends, with APP_DEBUG off, for an error a JSON request (Accept: application/json) ends with: status, Allow, Content-Type, Cache-Control (Symfony\'s "no-cache, private" for a response without cache headers) and the body. `render` is the handler\'s path: prepareJsonResponse (every HTTP exception, a model that isn\'t found after prepareException, the router\'s 404 and 405, and any other error as "Server Error") encodes convertExceptionToArray($e) with JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES (four-space indent, `/` as it is, characters past ASCII as \\uXXXX); invalidJson (a validation error) and unauthenticated use response()->json() without flags (`/` as \\/). Written and checked by examples/medialibrary/php/tests/Feature/ErrorJsonTest.php; the Rust runtime (errors.rs) and the Go runtime (php/php_test.go) carry the same table.',
                'produced' => ['laravel' => app()->version()],
                'cases' => $cases,
            ];
            file_put_contents(self::TABLE, json_encode($table, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n");
            $this->markTestSkipped('wrote '.realpath(self::TABLE));
        }

        $table = json_decode((string) file_get_contents(self::TABLE), true);
        $this->assertCount(count($table['cases']), $cases);
        $this->assertContains('a model that is not found', array_column($table['cases'], 'name'));
        foreach ($table['cases'] as $i => $case) {
            if ($hides && $case['name'] === 'a model that is not found') {
                $case['body'] = "{\n    \"message\": \"Not Found\"\n}";
            }
            $this->assertSame($case, $cases[$i], json_encode($case));
        }
    }
}
