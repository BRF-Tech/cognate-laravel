<?php

namespace Tests\Feature;

use App\Models\User;
use Illuminate\Encryption\Encrypter;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;
use Cognate\Bridge\Signer;
use Symfony\Component\HttpFoundation\Cookie;
use Tests\TestCase;

/**
 * POST /_cognate-bridge/session/touch: what StartSession does to the PHP session on every `web`
 * request, for a request the Rust app answers: the session the browser's cookies name (or a new
 * one), saved again, and only its ID, its CSRF token, whether it is new, the cookie's settings and
 * whether the CSRF middleware adds XSRF-TOKEN back.
 */
class BridgeSessionTouchTest extends TestCase
{
    use RefreshDatabase;

    private const PASSWORD = 'example-password';

    protected function setUp(): void
    {
        parent::setUp();

        $directory = sys_get_temp_dir().'/cognate-example-sessions-'.bin2hex(random_bytes(4));
        mkdir($directory, 0777, true);
        config([
            'session.driver' => 'file',
            'session.files' => $directory,
            'session.cookie' => 'example_php_session',
            'session.lifetime' => 120,
            'session.lottery' => [0, 100],
        ]);
    }

    protected function tearDown(): void
    {
        $csrf = self::csrfMiddleware();
        if (method_exists($csrf, 'flushState')) {
            $csrf::flushState();
        }
        Carbon::setTestNow();

        parent::tearDown();
    }

    public function test_without_a_session_cookie_a_new_session_starts_with_a_token(): void
    {
        $result = $this->touch(new \stdClass);

        $this->assertTrue($result['started']);
        $this->assertMatchesRegularExpression('/^[A-Za-z0-9]{40}$/', $result['id']);
        $this->assertMatchesRegularExpression('/^[A-Za-z0-9]{40}$/', $result['token']);
        $this->assertSame($result['token'], $this->sessionData($result['id'])['_token']);
    }

    public function test_the_browsers_session_is_resumed_with_its_own_token(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $token = $this->sessionData($id)['_token'];

        $result = $this->touch($cookies);

        $this->assertFalse($result['started']);
        $this->assertSame($id, $result['id']);
        $this->assertSame($token, $result['token']);
        // The login is still there: the touch only saved the session again.
        $this->assertArrayHasKey(auth()->guard('web')->getName(), $this->sessionData($id));

        // A cookie that Laravel Rust's EncryptCookies already decrypted names the same session.
        $this->assertSame($id, $this->touch(['example_php_session' => $id])['id']);
    }

    public function test_a_cookie_that_names_no_valid_session_gives_a_new_one(): void
    {
        $result = $this->touch(['example_php_session' => 'not-an-id']);

        $this->assertTrue($result['started']);
        $this->assertNotSame('not-an-id', $result['id']);
        $this->assertFileExists(config('session.files').'/'.$result['id']);
    }

    public function test_every_touch_saves_the_session_file_again(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $path = config('session.files').'/'.$id;
        touch($path, time() - 3600);
        clearstatcache();

        $this->touch($cookies);
        clearstatcache();

        $this->assertGreaterThanOrEqual(time() - 60, filemtime($path));
    }

    public function test_every_touch_saves_the_database_sessions_last_activity(): void
    {
        config(['session.driver' => 'database', 'session.table' => 'sessions']);
        Carbon::setTestNow('2026-02-01 08:00:00');
        $result = $this->touch(new \stdClass);
        $this->assertSame(Carbon::now()->getTimestamp(), (int) DB::table('sessions')->where('id', $result['id'])->value('last_activity'));

        Carbon::setTestNow('2026-02-01 09:00:00');
        $again = $this->touch(['example_php_session' => $result['id']]);

        $this->assertSame($result['id'], $again['id']);
        $this->assertFalse($again['started']);
        $this->assertSame(Carbon::now()->getTimestamp(), (int) DB::table('sessions')->where('id', $result['id'])->value('last_activity'));
    }

    public function test_database_session_rows_follow_the_browser_through_logout(): void
    {
        config(['session.driver' => 'database', 'session.table' => 'sessions', 'cognate-bridge.session.keys' => ['desk']]);
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $row = static fn (string $key) => (array) DB::table('sessions')->where('id', $key)
            ->first(['user_id', 'ip_address', 'user_agent']);
        $server = ['REMOTE_ADDR' => '192.0.2.12', 'HTTP_USER_AGENT' => 'Example browser', 'HTTP_X_FORWARDED_FOR' => '198.51.100.7'];
        auth()->forgetGuards();
        $this->app->forgetInstance('auth.driver');
        $this->call('GET', '/whoami', [], $cookies, [], $server)->assertOk();
        $expected = $row($id);
        $this->assertNotNull($expected['user_id']);
        $this->assertSame('192.0.2.12', $expected['ip_address']);
        $client = ['ip' => $expected['ip_address'], 'user_agent' => $expected['user_agent']];
        $input = ['cookies' => $cookies, 'client' => $client];
        foreach (['session/touch', 'session/write'] as $endpoint) {
            DB::table('sessions')->where('id', $id)->update(['user_id' => null, 'ip_address' => null, 'user_agent' => null]);
            auth()->forgetGuards();
            $this->bridge('POST', $endpoint, $input + ['ops' => [['op' => 'put', 'key' => 'desk', 'value' => 7]]])->assertOk();
            $this->assertSame($expected, $row($id), $endpoint);
            $before = DB::table('sessions')->where('id', $id)->first();
            $this->bridge('POST', 'auth/user', ['cookies' => $cookies])->assertOk()->assertJsonPath('result.user.id', $expected['user_id']);
            $this->assertTrue($before == DB::table('sessions')->where('id', $id)->first());
        }

        auth()->forgetGuards();
        $this->app->forgetInstance('auth.driver');
        $logout = $this->call('POST', '/logout', [], $cookies, [], $server)->assertOk();
        $this->assertSame([], $row($id));
        $next = $logout->getCookie('example_php_session')->getValue();
        $guest = $row($next);
        $this->assertNull($guest['user_id']);
        $this->touchRaw(['cookies' => ['example_php_session' => $next], 'client' => $client])->assertOk();
        $this->assertSame($guest, $row($next));
        $this->bridge('POST', 'auth/user', ['cookies' => $cookies])->assertOk()->assertJsonPath('result.user', null);
        $this->assertSame([], $row($id));
    }

    public function test_the_previous_url_is_kept_when_the_rust_app_sends_it(): void
    {
        $result = $this->touch(new \stdClass, ['url' => 'http://localhost/posts?page=2', 'route' => 'posts.index']);

        $data = $this->sessionData($result['id']);
        $this->assertSame('http://localhost/posts?page=2', $data['_previous']['url']);
        $this->assertSame('posts.index', $data['_previous']['route']);

        $this->touchRaw(['cookies' => new \stdClass, 'previous' => ['url' => 7]])->assertStatus(400);
    }

    public function test_the_answer_holds_the_listed_fields_and_no_other_session_attribute(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        config(['cognate-bridge.session.keys' => ['shift_note']]);
        $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'ops' => [
            ['op' => 'put', 'key' => 'shift_note', 'value' => 'swordfish-note'],
        ]])->assertOk();
        $this->assertSame('swordfish-note', $this->sessionData($id)['shift_note']);

        $response = $this->touchRaw(['cookies' => $cookies])->assertOk();

        $this->assertSame(['ok', 'result'], array_keys($response->json()));
        $this->assertSame(['id', 'token', 'started', 'config', 'xsrf', 'flash_consumed', 'flash_pending'], array_keys($response->json('result')));
        $this->assertSame(
            ['cookie', 'lifetime', 'expire_on_close', 'path', 'domain', 'secure', 'http_only', 'same_site', 'partitioned'],
            array_keys($response->json('result.config')),
        );
        $content = (string) $response->getContent();
        $this->assertStringNotContainsString('swordfish-note', $content);
        $this->assertStringNotContainsString('shift_note', $content);
        $this->assertStringNotContainsString(auth()->guard('web')->getName(), $content);
        $this->assertStringNotContainsString('_previous', $content);
    }

    /**
     * php-session-csrf, fail closed: a flash for this request (`_flash.old`) is aged by the touch as PHP's own
     * request would age it (Store::save, Store.php:181-185), and the answer says so, without the
     * flash's values. PHP's next request finds it consumed, as it would after a page of its own.
     */
    public function test_a_flash_for_this_request_is_consumed_as_php_consumes_it_and_reported(): void
    {
        $this->flashProbeRoute();

        // PHP alone: the request after the flash sees it, the one after that doesn't.
        $cookies = $this->login();
        $this->flashStatus($cookies, 'Saved.');
        $this->assertSame('Saved.', $this->call('GET', '/flash-probe', [], $cookies)->assertOk()->json('status'));
        $this->assertNull($this->call('GET', '/flash-probe', [], $cookies)->json('status'));

        // A touch in its place: it consumes the flash and says so, and PHP's next request finds
        // it gone, as after a page of its own.
        $this->flashStatus($cookies, 'Saved again.');
        $id = $this->decryptCookie($cookies['example_php_session']);
        $this->assertSame(['status'], $this->sessionData($id)['_flash']['old']);
        $result = $this->touch($cookies);
        $this->assertTrue($result['flash_consumed']);
        $this->assertArrayNotHasKey('status', $this->sessionData($id));
        $this->assertSame([], $this->sessionData($id)['_flash']['old']);
        $this->assertNull($this->call('GET', '/flash-probe', [], $cookies)->json('status'));

        // No flash: false, and nothing changes in what PHP's requests see.
        $this->assertFalse($this->touch($cookies)['flash_consumed']);
        $this->flashStatus($cookies, 'Third.');
        $this->assertSame('Third.', $this->call('GET', '/flash-probe', [], $cookies)->json('status'));
    }

    public function test_the_answer_says_no_flash_for_a_new_session(): void
    {
        $this->assertFalse($this->touch(new \stdClass)['flash_consumed']);
    }

    /**
     * Behind the connector (docs/connector.md): a peek with a flash pending changes nothing in the
     * session (no save, so the flash isn't aged) and answers flash_pending; the request then goes
     * to PHP, which shows the flash as if the Rust app had never seen the request.
     */
    public function test_a_peek_with_a_pending_flash_changes_nothing_and_php_still_shows_it(): void
    {
        $this->flashProbeRoute();
        $cookies = $this->login();
        $this->flashStatus($cookies, 'Saved.');
        $id = $this->decryptCookie($cookies['example_php_session']);
        $path = config('session.files').'/'.$id;
        touch($path, time() - 3600);
        clearstatcache();
        $before = [file_get_contents($path), filemtime($path)];

        $response = $this->touchRaw(['cookies' => $cookies, 'previous' => ['url' => 'http://localhost/elsewhere', 'route' => null], 'peek_flash' => true])->assertOk();

        $response->assertExactJson(['ok' => true, 'result' => [
            'id' => null, 'token' => null, 'started' => false, 'config' => null, 'xsrf' => false, 'flash_consumed' => false, 'flash_pending' => true,
        ]]);
        $this->assertStringNotContainsString('Saved.', (string) $response->getContent());
        clearstatcache();
        $this->assertSame($before, [file_get_contents($path), filemtime($path)]);
        $this->assertSame('Saved.', $this->call('GET', '/flash-probe', [], $cookies)->assertOk()->json('status'));
        $this->assertNull($this->call('GET', '/flash-probe', [], $cookies)->json('status'));
    }

    public function test_a_peek_without_a_flash_touches_the_session_as_usual(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $path = config('session.files').'/'.$id;
        touch($path, time() - 3600);
        clearstatcache();

        $result = $this->touchRaw(['cookies' => $cookies, 'previous' => null, 'peek_flash' => true])->assertOk()->json('result');

        $this->assertSame($id, $result['id']);
        $this->assertFalse($result['flash_pending']);
        $this->assertFalse($result['flash_consumed']);
        clearstatcache();
        $this->assertGreaterThanOrEqual(time() - 60, filemtime($path));
        $this->assertFalse($this->touchRaw(['cookies' => new \stdClass, 'peek_flash' => true])->assertOk()->json('result.flash_pending'));
    }

    public function test_peek_flash_must_be_a_boolean(): void
    {
        foreach (['yes', 1, null, []] as $value) {
            $this->touchRaw(['cookies' => new \stdClass, 'peek_flash' => $value])->assertStatus(400);
        }
    }

    public function test_the_cookie_settings_are_the_apps_and_the_csrf_configuration_stays_in_php(): void
    {
        $csrf = self::csrfMiddleware();
        $csrf::except(['webhooks/*']);
        config(['session.same_site' => 'strict', 'session.secure' => true, 'session.domain' => '.example.test', 'session.expire_on_close' => true]);

        $response = $this->touchRaw(['cookies' => new \stdClass])->assertOk();
        $result = $response->json('result');

        $this->assertSame([
            'cookie' => 'example_php_session',
            'lifetime' => 120,
            'expire_on_close' => true,
            'path' => '/',
            'domain' => '.example.test',
            'secure' => true,
            'http_only' => true,
            'same_site' => 'strict',
            'partitioned' => false,
        ], $result['config']);
        $this->assertTrue($result['xsrf']);
        // The generated check reads the CSRF configuration from the app's code (the IR), never
        // from this answer.
        $this->assertStringNotContainsString('webhooks', (string) $response->getContent());

        // `originOnly` (Laravel 13) sends no XSRF-TOKEN (shouldAddXsrfTokenCookie).
        if (method_exists($csrf, 'useOriginOnly')) {
            $csrf::useOriginOnly(true);
            $this->assertFalse($this->touch(new \stdClass)['xsrf']);
        }
    }

    public function test_on_laravel_12_the_web_groups_validate_csrf_token_adds_xsrf_token(): void
    {
        if (self::laravelMajor() !== 12) {
            $this->markTestSkipped('Laravel 12 only.');
        }

        $this->assertContains('Illuminate\Foundation\Http\Middleware\ValidateCsrfToken', $this->webGroup());
        $this->assertTrue($this->touch(new \stdClass)['xsrf']);
    }

    public function test_on_laravel_13_the_web_groups_prevent_request_forgery_adds_xsrf_token(): void
    {
        if (self::laravelMajor() !== 13) {
            $this->markTestSkipped('Laravel 13 only.');
        }

        $this->assertContains('Illuminate\Foundation\Http\Middleware\PreventRequestForgery', $this->webGroup());
        $this->assertTrue($this->touch(new \stdClass)['xsrf']);
    }

    public function test_a_csrf_middleware_that_sets_no_cookie_is_reported(): void
    {
        // The app's subclass with `$addHttpCookie = false`, on either version.
        $csrf = self::csrfMiddleware();
        $middleware = $this->app->make($csrf);
        (fn () => $this->addHttpCookie = false)->call($middleware);
        $this->app->instance($csrf, $middleware);

        $this->assertFalse($this->touch(new \stdClass)['xsrf']);
    }

    public function test_without_a_session_driver_there_is_no_session_and_no_cookie(): void
    {
        config(['session.driver' => null]);
        $files = glob(config('session.files').'/*') ?: [];

        $this->touchRaw(['cookies' => new \stdClass])->assertOk()->assertExactJson(['ok' => true, 'result' => [
            'id' => null, 'token' => null, 'started' => false, 'config' => null, 'xsrf' => false, 'flash_consumed' => false, 'flash_pending' => false,
        ]]);
        $this->assertSame($files, glob(config('session.files').'/*') ?: []);
    }

    public function test_the_cookie_session_driver_is_refused(): void
    {
        config(['session.driver' => 'cookie']);

        $this->touchRaw(['cookies' => new \stdClass])->assertStatus(500)->assertJsonPath('error.code', 'session_driver_unsupported');
    }

    public function test_a_forged_a_stale_an_unsigned_and_a_replayed_call_is_refused(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $path = config('session.files').'/'.$id;
        touch($path, time() - 3600);
        clearstatcache();
        $before = filemtime($path);
        $body = ['cookies' => $cookies];

        // Signed with another key.
        $this->bridge('POST', 'session/touch', $body, key: 'base64:'.base64_encode(random_bytes(32)))->assertStatus(401);
        // Two minutes old (the window is 30 s).
        $this->bridge('POST', 'session/touch', $body, timestamp: time() - 120)->assertStatus(401);
        // Signed for another endpoint.
        $this->bridge('POST', 'session/touch', $body, signedEndpoint: 'session/write')->assertStatus(401);
        // Not signed at all: the same 404 as a path the app doesn't have (VerifyBridgeRequest).
        $this->unsigned('POST', 'session/touch', json_encode($body, JSON_THROW_ON_ERROR))
            ->assertStatus(404)
            ->assertJsonPath('error.code', 'not_found');
        clearstatcache();
        $this->assertSame($before, filemtime($path));

        // The same signed request twice: the nonce is accepted once.
        $content = json_encode($body, JSON_THROW_ON_ERROR);
        $timestamp = (string) time();
        $nonce = bin2hex(random_bytes(16));
        $signature = Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::requestPayload('POST', 'session/touch', $timestamp, $nonce, $content));
        $headers = ['X-Cognate-Bridge-Timestamp' => $timestamp, 'X-Cognate-Bridge-Nonce' => $nonce, 'X-Cognate-Bridge-Signature' => $signature];
        $this->unsigned('POST', 'session/touch', $content, $headers)->assertOk();
        $this->unsigned('POST', 'session/touch', $content, $headers)->assertStatus(401);
    }

    /**
     * @param  array<string, string>|\stdClass  $cookies
     * @param  array{url: string, route: string|null}|null  $previous
     * @return array{id: string|null, token: string|null, started: bool, config: array<string, mixed>|null, xsrf: bool}
     */
    /**
     * The installed Laravel's CSRF middleware: Laravel 13's PreventRequestForgery, Laravel 12's
     * ValidateCsrfToken (named as text, so the other version's class is never loaded).
     *
     * @return class-string
     */
    private static function csrfMiddleware(): string
    {
        return class_exists('Illuminate\Foundation\Http\Middleware\PreventRequestForgery')
            ? 'Illuminate\Foundation\Http\Middleware\PreventRequestForgery'
            : 'Illuminate\Foundation\Http\Middleware\ValidateCsrfToken';
    }

    private static function laravelMajor(): int
    {
        return (int) explode('.', app()->version())[0];
    }

    /**
     * @return list<string>
     */
    private function webGroup(): array
    {
        return array_values(array_filter(
            (array) (app('router')->getMiddlewareGroups()['web'] ?? []),
            'is_string',
        ));
    }

    private function touch(array|\stdClass $cookies, ?array $previous = null): array
    {
        return $this->touchRaw(['cookies' => $cookies, 'previous' => $previous])->assertOk()->json('result');
    }

    /**
     * @param  array<string, mixed>  $body
     */
    private function touchRaw(array $body): \Illuminate\Testing\TestResponse
    {
        return $this->bridge('POST', 'session/touch', $body);
    }

    /**
     * @return array<string, mixed>
     */
    private function sessionData(string $id): array
    {
        $path = config('session.files').'/'.$id;
        $this->assertFileExists($path);

        return unserialize(file_get_contents($path));
    }

    /**
     * Logs in through the app's real login route and returns the cookies the browser would keep,
     * encrypted as they are on the wire.
     *
     * @return array<string, string>
     */
    private function login(): array
    {
        User::query()->create(['name' => 'Ada Example', 'email' => 'ada@example.com', 'password' => self::PASSWORD]);
        $response = $this->call('POST', '/login', ['email' => 'ada@example.com', 'password' => self::PASSWORD, 'remember' => '0'], [], [], ['HTTP_ACCEPT' => 'application/json']);
        $response->assertOk();

        $cookies = [];
        foreach ($response->headers->getCookies() as $cookie) {
            /** @var Cookie $cookie */
            if ($cookie->getName() === 'XSRF-TOKEN' || $cookie->getValue() === null || $cookie->getValue() === '') {
                continue;
            }
            $cookies[$cookie->getName()] = $cookie->getValue();
        }
        $this->assertArrayHasKey('example_php_session', $cookies);

        return $cookies;
    }

    /** A `web` route that reads the flash, as a page of the app would. */
    private function flashProbeRoute(): void
    {
        Route::middleware('web')->get('/flash-probe', fn () => response()->json(['status' => session('status')]));
    }

    /** Flashes `status` into the browser's session, as a redirect with `->with()` does. */
    private function flashStatus(array $cookies, string $value): void
    {
        $store = clone app('session')->driver();
        $store->setId($this->decryptCookie($cookies['example_php_session']));
        $store->start();
        $store->flash('status', $value);
        $store->save();
    }

    private function decryptCookie(string $value): string
    {
        /** @var Encrypter $encrypter */
        $encrypter = app('encrypter');
        $plain = $encrypter->decrypt($value, false);

        return substr($plain, strpos($plain, '|') + 1);
    }
}
