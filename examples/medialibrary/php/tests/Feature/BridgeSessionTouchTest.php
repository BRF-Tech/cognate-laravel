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

    public function test_a_garbage_collection_in_the_touch_neither_loses_a_new_session_nor_brings_one_back(): void
    {
        config(['session.driver' => 'database', 'session.table' => 'sessions', 'session.lottery' => [1, 1]]);
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $row = static fn () => DB::table('sessions')->where('id', $id);
        $data = static fn (): array => unserialize(base64_decode((string) $row()->value('payload')));
        $key = auth()->guard('web')->getName();
        $touch = fn (): array => $this->bridge('POST', 'session/touch', ['cookies' => $cookies])->assertOk()->json('result');

        // A session in use stays as it was.
        $this->assertSame($id, $touch()['id']);
        $this->assertArrayHasKey($key, $data());

        // An expired one: its row is deleted by this very request, and the new session is there.
        $live = (array) $row()->first();
        $row()->update(['last_activity' => 1]);
        $new = $touch();
        $this->assertSame([$id, 1], [$new['id'], $row()->count()]);
        $this->assertSame($new['token'], $data()['_token']);
        $this->assertArrayNotHasKey($key, $data());

        // A logout in another tab, between this request's garbage collection and its save, stands.
        $row()->update($live);
        $collected = 0;
        DB::listen(function ($query) use (&$collected, $row): void {
            if (str_starts_with($query->sql, 'delete') && str_contains($query->sql, 'last_activity')) {
                $collected++;
                $row()->delete();
            }
        });
        $touch();
        $this->assertSame([1, 0], [$collected, $row()->count()]);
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

    public function test_asked_for_the_user_the_touch_names_the_sessions_user_without_a_query(): void
    {
        $cookies = $this->login();
        DB::flushQueryLog();
        DB::enableQueryLog();

        $result = $this->touchUser($cookies);

        $this->assertSame([], DB::getQueryLog());
        $this->assertSame(['id' => User::query()->value('id'), 'ask' => false, 'password' => null], $result['user']);
        $this->assertArrayNotHasKey('user', $this->touch($cookies));
    }

    public function test_only_a_session_without_a_user_and_without_a_remember_cookie_is_a_guest(): void
    {
        $guest = ['id' => null, 'ask' => false, 'password' => null];
        $this->assertSame($guest, $this->touchUser(new \stdClass)['user']);

        $recaller = auth()->guard('web')->getRecallerName();
        $this->assertSame(['id' => null, 'ask' => true, 'password' => null], $this->touchUser([$recaller => '1|token|hash'])['user']);
    }

    public function test_the_password_hash_comes_only_where_the_web_group_authenticates_sessions(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        app('router')->pushMiddlewareToGroup('web', \Illuminate\Session\Middleware\AuthenticateSession::class);
        $user = User::query()->firstOrFail();
        $mac = hash_hmac('sha256', $user->getAuthPassword(), config('app.key'));
        $this->putInSession($id, 'password_hash_web', $mac);

        $this->assertSame(['id' => $user->id, 'ask' => false, 'password' => ['hash' => $mac, 'mac' => true]], $this->touchUser($cookies)['user']);

        // It is there: no query, and a held touch writes nothing.
        $before = file_get_contents(config('session.files').'/'.$id);
        DB::flushQueryLog();
        DB::enableQueryLog();
        $this->touchRaw(['cookies' => $cookies, 'hold' => true] + self::REMEMBERING)->assertOk();
        $this->assertSame([], DB::getQueryLog());
        $this->assertSame($before, file_get_contents(config('session.files').'/'.$id));

        // Without one in the session, the first touch keeps it there, as AuthenticateSession does: a held one too,
        // which changes nothing else.
        foreach ([false, true] as $hold) {
            $this->putInSession($id, 'password_hash_web', null);
            $this->flashStatus($cookies, 'Saved.');
            $before = $this->sessionData($id);
            $told = $this->touchRaw(['cookies' => $cookies, 'hold' => $hold] + self::REMEMBERING)->assertOk()->json('result');
            $this->assertSame(['id' => $user->id, 'ask' => false, 'password' => ['hash' => $mac, 'mac' => true]], $told['user']);
            $after = $this->sessionData($id);
            $this->assertSame($mac, $after['password_hash_web']);
            if ($hold) {
                unset($after['password_hash_web']);
                $this->assertEquals($before, $after);
            }
        }

        // A password changed after that ends the session.
        $user->forceFill(['password' => 'another one'])->save();
        $this->assertTrue($this->touchUser($cookies, true)['user']['ended']);
    }

    public function test_a_session_from_before_a_password_change_is_ended_only_when_asked_and_only_when_php_finds_it_so(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $user = User::query()->firstOrFail();
        $this->putInSession($id, 'password_hash_web', 'an older hash');
        $this->putInSession($id, 'cart', 'kept');

        // No AuthenticateSession in the web group: PHP keeps the login.
        $this->assertArrayNotHasKey('ended', $this->touchUser($cookies, true)['user']);
        app('router')->pushMiddlewareToGroup('web', \Illuminate\Session\Middleware\AuthenticateSession::class);
        $this->assertSame($user->id, $this->touchUser($cookies)['user']['id']);

        // The hash is the user's: nothing ends.
        $this->putInSession($id, 'password_hash_web', $user->getAuthPassword());
        $this->assertSame($user->id, $this->touchUser($cookies, true)['user']['id']);

        $this->putInSession($id, 'password_hash_web', 'an older hash');
        \Illuminate\Support\Facades\Event::fake([\Illuminate\Auth\Events\CurrentDeviceLogout::class]);
        $this->assertSame(['ended' => true, 'forget' => null, 'id' => null, 'ask' => false, 'password' => null], $this->touchUser($cookies, true)['user']);
        $store = clone app('session')->driver();
        $store->flush();
        $store->setId($id);
        $store->start();
        $this->assertNull($store->get('cart'));
        $this->assertNull($store->get(auth()->guard('web')->getName()));

        // Another request ended it before this one asked: this one ends too, and takes nothing from it.
        $store->put('cart', 'of the other request');
        $store->save();
        $this->assertSame(['ended' => true, 'forget' => null, 'id' => null, 'ask' => false, 'password' => null], $this->touchUser($cookies, true)['user']);
        $this->assertSame('of the other request', $this->sessionData($id)['cart']);
    }

    public function test_a_guard_that_is_not_listed_and_a_body_without_the_visitor_are_refused(): void
    {
        $body = ['cookies' => new \stdClass, 'previous' => null];
        $this->touchRaw($body + ['user' => 'admin', 'client' => ['ip' => null, 'user_agent' => '']])->assertStatus(403);
        $this->touchRaw($body + ['user' => 'web'])->assertStatus(400);
        $this->touchRaw($body + ['user' => 'web', 'client' => ['ip' => 'nowhere', 'user_agent' => '']])->assertStatus(400);
    }

    private function sessionsTable(): void
    {
        \Illuminate\Support\Facades\Schema::dropIfExists('sessions');
        \Illuminate\Support\Facades\Schema::create('sessions', function ($table): void {
            $table->string('id')->primary();
            $table->foreignId('user_id')->nullable();
            $table->string('ip_address', 45)->nullable();
            $table->text('user_agent')->nullable();
            $table->longText('payload');
            $table->integer('last_activity');
        });
        config(['session.driver' => 'database']);
    }

    public function test_the_database_sessions_row_keeps_the_visitor_and_not_the_bridge(): void
    {
        $this->sessionsTable();
        $cookies = $this->login();

        $result = $this->touchUser($cookies);

        $row = DB::table('sessions')->where('id', $result['id'])->first();
        $this->assertSame([$result['user']['id'], '203.0.113.7', 'Example Browser'], [(int) $row->user_id, $row->ip_address, $row->user_agent]);
    }

    /**
     * A browser whose session has lost its login and that still has its remember-me cookie, and the
     * session's ID. Every login counts in `$logins`.
     *
     * @return array{array<string, string>, string}
     */
    private function remembered(int &$logins): array
    {
        $cookies = $this->login(true);
        $this->assertArrayHasKey(auth()->guard('web')->getRecallerName(), $cookies);
        $id = $this->decryptCookie($cookies['example_php_session']);
        // The login keeps the password hash beside it, and a session that expired has neither.
        $this->putInSession($id, auth()->guard('web')->getName(), null);
        $this->putInSession($id, 'password_hash_web', null);
        $this->putInSession($id, 'cart', 'kept');
        \Illuminate\Support\Facades\Event::listen(\Illuminate\Auth\Events\Login::class, function () use (&$logins): void {
            $logins++;
        });

        return [$cookies, $id];
    }

    /**
     * The password hash Laravel's own guard leaves in a session without one when this cookie logs its user
     * in, and null where it leaves none: only a newer Laravel's does.
     */
    private function hashLaravelKeeps(array $cookies): ?string
    {
        $web = auth()->guard('web');
        $name = $web->getRecallerName();
        $store = new \Illuminate\Session\Store('own', new \Illuminate\Session\NullSessionHandler);
        $request = new \Illuminate\Http\Request(cookies: [$name => $this->decryptCookie($cookies[$name])]);
        $key = method_exists($web, 'hashPasswordForCookie') ? ['hashKey' => config('app.key')] : [];
        $own = new \Illuminate\Auth\SessionGuard('web', $web->getProvider(), $store, $request, ...$key);
        $this->assertSame(User::query()->value('id'), $own->user()?->getAuthIdentifier());
        $this->assertTrue($own->viaRemember());

        return $store->get('password_hash_web');
    }

    /**
     * The close of a request that asked who is logged in, after its touch.
     *
     * @return array<string, mixed>
     */
    private function closing(array $cookies): array
    {
        $held = $this->touchRaw(['cookies' => $cookies, 'login' => 'later'] + self::REMEMBERING)->assertOk()->json('result');
        $this->assertTrue($held['held']);

        return ['cookies' => $cookies, 'close' => true, 'flash_seen' => $held['flash_seen'], 'ops' => [['op' => 'remembered', 'kept' => $held['kept'], 'login' => true]]];
    }

    /** Two requests with one old session: the first to log in moves it while the other still runs. */
    public function test_a_request_another_one_overtakes_keeps_the_sessions_data_as_phps_own_does(): void
    {
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $overtake = fn (): array => app(\Cognate\Bridge\SessionToucher::class)->touch(['cookies' => $cookies, 'login' => 'now'] + self::REMEMBERING);
        $old = file_get_contents(config('session.files').'/'.$id);
        $key = auth()->guard('web')->getName();
        $of = function (string $id) use ($key): array {
            $data = $this->sessionData($id);
            unset($data['_token'], $data['_previous']);
            ksort($data);

            return [$data['cart'] ?? null, $data[$key] ?? null, $data];
        };

        // PHP's own two.
        $first = null;
        Route::middleware('web')->get('/overtaken', function () use ($overtake, &$first) {
            $first = $overtake();

            return response()->json(['id' => auth()->id()]);
        });
        auth()->forgetGuards();
        // Every request of a test has the same store, and starting it keeps what an earlier one left there.
        app('session')->driver()->flush();
        $response = $this->call('GET', '/overtaken', [], $cookies)->assertOk()->assertJson(['id' => User::query()->value('id')]);
        $php = null;
        foreach ($response->headers->getCookies() as $cookie) {
            $php = $cookie->getName() === 'example_php_session' ? $this->decryptCookie($cookie->getValue()) : $php;
        }
        $this->assertFileDoesNotExist(config('session.files').'/'.$id);
        $this->assertNotContains($php, [$id, $first['id']]);
        $want = $of($php);
        $this->assertSame(['kept', User::query()->value('id')], [$want[0], $want[1]]);

        // The same through the bridge.
        file_put_contents(config('session.files').'/'.$id, $old);
        $close = $this->closing($cookies);
        $first = $overtake();
        $this->assertFileDoesNotExist(config('session.files').'/'.$id);
        $done = $this->bridge('POST', 'session/write', $close)->assertOk()->json('result');
        $this->assertNotContains($done['id'], [$id, $first['id']]);
        $this->assertSame([$want, $want], [$of($done['id']), $of($first['id'])]);

        // One that never asked saves what it had, without a login.
        file_put_contents(config('session.files').'/'.$id, $old);
        $close = $this->closing($cookies);
        $close['ops'][0]['login'] = false;
        $overtake();
        $done = $this->bridge('POST', 'session/write', $close)->assertOk()->json('result');
        $this->assertSame([$id, 'kept', null], [$done['id'], ...array_slice($of($id), 0, 2)]);
    }

    /**
     * A holds the session, B logs in and moves it, C comes with the old cookie and gets an empty session
     * under the old ID, and then A closes.
     */
    public function test_an_empty_session_a_third_request_started_under_the_old_id_is_not_the_held_one(): void
    {
        config(['cognate-bridge.session.keys' => ['desk']]);
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $file = config('session.files').'/'.$id;
        $key = auth()->guard('web')->getName();
        $old = file_get_contents($file);
        $between = function () use ($cookies, $id): void {
            $first = $this->touchRaw(['cookies' => $cookies, 'login' => 'now'] + self::REMEMBERING)->assertOk()->json('result');
            $this->assertNotSame($id, $first['id']);
            $third = $this->touchRaw(['cookies' => ['example_php_session' => $cookies['example_php_session']]])->assertOk()->json('result');
            $this->assertSame($id, $third['id']);
            $this->assertArrayNotHasKey('cart', $this->sessionData($id));
            $this->putInSession($id, 'third', 'its own');
        };
        foreach ([true, false] as $asked) {
            file_put_contents($file, $old);
            $close = $this->closing($cookies);
            $close['ops'][0]['login'] = $asked;
            $close['ops'][] = ['op' => 'put', 'key' => 'desk', 'value' => 7];
            $between();
            $done = $this->bridge('POST', 'session/write', $close)->assertOk()->json('result');
            $data = $this->sessionData($done['id']);
            $this->assertSame(['kept', 7, $asked, false], [$data['cart'] ?? null, $data['desk'], isset($data[$key]), isset($data['third'])]);
            $this->assertSame($asked, $done['id'] !== $id);
            $this->assertSame($done['token'], $data['_token']);
        }

        // Too large to keep: refused, and the third request's session stays as it is.
        file_put_contents($file, $old);
        $this->putInSession($id, 'cart', str_repeat('large ', 100_000));
        $close = $this->closing($cookies);
        $between();
        $third = file_get_contents($file);
        $this->bridge('POST', 'session/write', $close)->assertStatus(409)->assertJsonPath('error.code', 'session_moved');
        $this->assertSame($third, file_get_contents($file));
    }

    public function test_the_next_token_is_new_every_time_and_only_for_the_session_and_cookie_it_was_made_for(): void
    {
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $ask = fn (array $cookies): array => $this->touchRaw(['cookies' => $cookies, 'login' => 'later'] + self::REMEMBERING)->assertOk()->json('result');
        $one = $ask($cookies);
        $two = $ask($cookies);
        $this->assertCount(3, array_unique([$one['token'], $one['next_token'], $two['next_token']]));

        // Nobody reads the token or the session out of `kept`, and a changed one is refused.
        $open = base64_decode($one['kept']);
        $this->assertStringNotContainsString($one['next_token'], $one['kept'].$open);
        $this->assertStringNotContainsString('cart', $open);
        $recaller = auth()->guard('web')->getRecallerName();
        $close = fn (array $cookies, string $kept) => $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'close' => true, 'ops' => [['op' => 'remembered', 'kept' => $kept, 'login' => true]]]);
        $close($cookies, substr($one['kept'], 0, -8).'AAAAAAAA')->assertStatus(400);
        $close($cookies, app('encrypter')->encrypt(['id' => $id]))->assertStatus(400);

        // The old session's ID without the cookie, the cookie with a session an attacker planted, another
        // visitor's cookie.
        $close(array_diff_key($cookies, [$recaller => 1]), $one['kept'])->assertStatus(400);
        $close(['example_php_session' => str_repeat('p', 40)] + $cookies, $one['kept'])->assertStatus(400);
        $close([$recaller => User::query()->value('id').'|another|hash'] + $cookies, $one['kept'])->assertStatus(400);
        $this->assertSame(0, $logins);

        // The ID the browser came with is worth nothing after the login.
        $done = $close($cookies, $one['kept'])->assertOk()->json('result');
        $this->assertSame([$one['next_token'], 1], [$done['token'], $logins]);
        $this->assertNotSame($id, $done['id']);
        $this->assertNull($this->touchUser(['example_php_session' => $id])['user']['id']);
    }

    public function test_a_logout_between_the_touch_and_the_close_is_not_undone(): void
    {
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $guard = auth()->guard('web');
        $other = 'login_admin_'.sha1(\Illuminate\Auth\SessionGuard::class);
        $store = clone app('session')->driver();
        $store->flush();
        $store->setId($id);
        $store->start();
        $store->put([$other => 9, 'password_hash_admin' => 'h', 'auth.password_confirmed_at' => 1, 'auth.kept' => 'yes']);
        $store->save();
        $old = file_get_contents(config('session.files').'/'.$id);
        $logins_in = fn (array $data): array => array_values(array_filter(array_keys(\Illuminate\Support\Arr::dot($data)), fn ($key) => preg_match('/^login_|^password_hash_|password_confirmed_at$/', (string) $key) === 1));
        $this->assertCount(3, $logins_in($this->sessionData($id)));
        $hash = $this->hashLaravelKeeps($cookies);
        $own = [$guard->getName(), ...($hash === null ? [] : ['password_hash_web'])];

        foreach ([true, false] as $asked) {
            // Moved by a login: the data comes back, no other login does.
            file_put_contents(config('session.files').'/'.$id, $old);
            $close = $this->closing($cookies);
            $close['ops'][0]['login'] = $asked;
            unlink(config('session.files').'/'.$id);
            $done = $this->bridge('POST', 'session/write', $close)->assertOk()->json('result');
            $data = $this->sessionData($done['id']);
            $this->assertSame(['kept', 'yes', $asked ? $own : []], [$data['cart'], $data['auth']['kept'], $logins_in($data)]);
            $this->assertSame($asked ? $hash : null, $data['password_hash_web'] ?? null);
        }
        $this->assertSame(1, $logins);

        foreach ([true, false] as $asked) {
            // Ended by a logout: nothing does.
            file_put_contents(config('session.files').'/'.$id, $old);
            $fresh = User::query()->firstOrFail();
            $close = $this->closing($cookies);
            $close['ops'][0]['login'] = $asked;
            $token = $fresh->getRememberToken();
            $guard->setUser($fresh);
            $guard->logout();
            $this->assertNotSame($token, $fresh->fresh()->getRememberToken());
            unlink(config('session.files').'/'.$id);
            $done = $this->bridge('POST', 'session/write', $close)->assertOk()->json('result');
            $data = $this->sessionData($done['id']);
            $this->assertSame([$id, [], false], [$done['id'], $logins_in($data), isset($data['cart'])]);
            // For the next round the browser has a good cookie again.
            User::query()->update(['remember_token' => $token]);
        }
        $this->assertSame(1, $logins);
    }

    public function test_a_session_too_large_to_keep_is_never_emptied_in_silence(): void
    {
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $this->putInSession($id, 'cart', str_repeat('large ', 100_000));
        $old = file_get_contents(config('session.files').'/'.$id);

        $close = $this->closing($cookies);
        $this->assertLessThan(2000, strlen($close['ops'][0]['kept']));
        $done = $this->bridge('POST', 'session/write', $close)->assertOk()->json('result');
        $this->assertSame(600_000, strlen($this->sessionData($done['id'])['cart']));

        file_put_contents(config('session.files').'/'.$id, $old);
        $close = $this->closing($cookies);
        unlink(config('session.files').'/'.$id);
        $this->bridge('POST', 'session/write', $close)->assertStatus(409)->assertJsonPath('error.code', 'session_moved');
        $this->assertSame(1, $logins);
        $this->assertFileDoesNotExist(config('session.files').'/'.$id);
    }

    public function test_a_remembered_visitor_whose_session_keeps_another_password_hash_is_ended_not_logged_in(): void
    {
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $user = User::query()->firstOrFail();
        $recaller = auth()->guard('web')->getRecallerName();
        $this->putInSession($id, 'password_hash_web', 'an older hash');

        app('router')->pushMiddlewareToGroup('web', \Illuminate\Session\Middleware\AuthenticateSession::class);
        foreach (['now', 'later'] as $login) {
            $told = $this->touchRaw(['cookies' => $cookies, 'login' => $login] + self::REMEMBERING)->assertOk()->json('result');
            $this->assertSame([$id, ['id' => $user->id, 'ask' => false, 'password' => ['hash' => 'an older hash', 'mac' => true]]], [$told['id'], $told['user']]);
            $this->assertArrayNotHasKey('held', $told);
            $this->assertArrayNotHasKey(auth()->guard('web')->getName(), $this->sessionData($id));
        }
        $this->assertSame(0, $logins);

        $ended = $this->touchRaw(['cookies' => $cookies, 'end' => true, 'intended' => 'http://localhost/desk'] + self::REMEMBERING)->assertOk()->json('result');
        $this->assertSame([true, $recaller, 1], [$ended['user']['ended'], $ended['user']['forget'], $logins]);
        $this->assertNotSame($id, $ended['id']);
        $this->assertFileDoesNotExist(config('session.files').'/'.$id);
        $data = $this->sessionData($ended['id']);
        $this->assertSame(['http://localhost/desk', false, false], [$data['url']['intended'], isset($data['cart']), isset($data[auth()->guard('web')->getName()])]);

        // The user's own hash stays, and the login is made.
        $this->putInSession($id, 'password_hash_web', $user->getAuthPassword());
        $in = $this->touchRaw(['cookies' => $cookies, 'login' => 'now'] + self::REMEMBERING)->assertOk()->json('result');
        $this->assertSame($user->id, $this->sessionData($in['id'])[auth()->guard('web')->getName()]);
    }

    /** Whether Laravel's guard finds the old password in the cookie itself or leaves it to AuthenticateSession. */
    public function test_a_cookie_from_before_a_password_change_never_logs_in_where_sessions_are_authenticated(): void
    {
        app('router')->pushMiddlewareToGroup('web', \Illuminate\Session\Middleware\AuthenticateSession::class);
        $this->sessionsTable();
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $name = auth()->guard('web')->getName();
        $recaller = auth()->guard('web')->getRecallerName();
        config(['cognate-bridge.session.keys' => ['desk']]);
        $saved = fn (string $id): array => unserialize(base64_decode((string) DB::table('sessions')->where('id', $id)->value('payload')));
        $close = $this->closing($cookies);
        User::query()->update(['password' => bcrypt('another one')]);

        // Changed while the request ran: what the handler wrote stays, and nobody is logged in.
        $close['ops'][] = ['op' => 'put', 'key' => 'desk', 'value' => 7];
        $done = $this->bridge('POST', 'session/write', $close)->assertOk()->json('result');
        $data = $saved($id);
        $this->assertSame([$id, 0, 7, 'kept'], [$done['id'], $logins, $data['desk'], $data['cart']]);
        $this->assertArrayNotHasKey($name, $data);
        $this->assertNull(DB::table('sessions')->where('id', $id)->value('user_id'));

        // Changed before: a guest, or a user whose password the caller finds to be another.
        foreach (['now', 'later'] as $login) {
            $told = $this->touchRaw(['cookies' => $cookies, 'login' => $login] + self::REMEMBERING)->assertOk()->json('result');
            $this->assertSame([$id, 0, false], [$told['id'], $logins, $told['user']['ask']]);
            $this->assertArrayNotHasKey('held', $told);
            $this->assertTrue($told['user']['id'] === null || ($told['user']['password']['hash'] ?? null) === '');
            $this->assertArrayNotHasKey($name, $saved($id));
        }
        $ended = $this->touchRaw(['cookies' => $cookies, 'end' => true] + self::REMEMBERING)->assertOk()->json('result');
        $this->assertSame([true, $recaller, null], [$ended['user']['ended'], $ended['user']['forget'], $ended['user']['id']]);
        $this->assertArrayNotHasKey($name, $saved($ended['id']));
        $this->assertSame(0, DB::table('sessions')->whereNotNull('user_id')->count());
    }

    public function test_a_user_without_a_password_stays_logged_in(): void
    {
        app('router')->pushMiddlewareToGroup('web', \Illuminate\Session\Middleware\AuthenticateSession::class);
        \Illuminate\Support\Facades\Schema::table('users', fn ($table) => $table->string('password')->nullable()->change());
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        // Without any, the newest Laravel's guard takes no remember cookie at all.
        User::query()->toBase()->update(['password' => '']);
        $user = User::query()->firstOrFail();
        $cookies[auth()->guard('web')->getRecallerName()] = $user->id.'|'.$user->getRememberToken().'|'.hash_hmac('sha256', '', (string) config('app.key'));
        $old = file_get_contents(config('session.files').'/'.$id);

        foreach (['now', 'later'] as $login) {
            file_put_contents(config('session.files').'/'.$id, $old);
            // AuthenticateSession leaves such a user alone, whatever the session keeps.
            $this->putInSession($id, 'password_hash_web', $login === 'now' ? null : 'an older hash');
            $in = $login === 'now'
                ? $this->touchRaw(['cookies' => $cookies, 'login' => 'now'] + self::REMEMBERING)->assertOk()->json('result.id')
                : $this->bridge('POST', 'session/write', $this->closing($cookies))->assertOk()->json('result.id');
            $data = $this->sessionData($in);
            $this->assertSame([$user->id, $login === 'now' ? null : 'an older hash'], [$data[auth()->guard('web')->getName()], $data['password_hash_web'] ?? null]);
            // The next request: the hash of an earlier login makes nobody a guest.
            $next = ['example_php_session' => $in];
            foreach (['', null] as $none) {
                User::query()->toBase()->update(['password' => $none]);
                $this->assertArrayNotHasKey('ended', $this->touchUser($next, true)['user']);
                $this->bridge('POST', 'auth/user', ['cookies' => $next])->assertOk()->assertJsonPath('result.user.id', $user->id)->assertJsonPath('result.user.via', 'session');
            }
            User::query()->toBase()->update(['password' => '']);
        }
        $this->assertSame(2, $logins);
    }

    public function test_what_the_touch_kept_is_good_for_one_requests_time(): void
    {
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        Carbon::setTestNow(Carbon::now()->startOfSecond());
        $close = $this->closing($cookies);
        $before = $this->sessionData($id);

        Carbon::setTestNow(Carbon::now()->addSeconds(301));
        $this->bridge('POST', 'session/write', $close)->assertStatus(409)->assertJsonPath('error.code', 'kept_expired');
        $this->assertSame([$before, 0], [$this->sessionData($id), $logins]);

        Carbon::setTestNow(Carbon::now()->subSecond());
        $this->bridge('POST', 'session/write', $close)->assertOk();
        $this->assertSame(1, $logins);
    }

    public function test_the_user_the_touch_names_is_the_one_it_logs_in(): void
    {
        $logins = 0;
        [$cookies] = $this->remembered($logins);
        DB::enableQueryLog();
        $result = $this->touchRaw(['cookies' => $cookies, 'login' => 'now'] + self::REMEMBERING)->assertOk()->json('result');
        $this->assertCount(1, array_filter(DB::getQueryLog(), fn ($query) => str_contains($query['query'], 'users')));
        $this->assertSame($result['user']['id'], $this->sessionData($result['id'])[auth()->guard('web')->getName()]);
    }

    public function test_the_close_keeps_what_another_request_wrote_in_between(): void
    {
        config(['cognate-bridge.session.keys' => ['desk']]);
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $close = $this->closing($cookies);
        $this->putInSession($id, 'cart', 'another request\'s');
        $close['ops'][] = ['op' => 'put', 'key' => 'desk', 'value' => 7];
        $done = $this->bridge('POST', 'session/write', $close)->assertOk()->json('result');
        $data = $this->sessionData($done['id']);
        $this->assertSame(['another request\'s', 7], [$data['cart'], $data['desk']]);
    }

    public function test_a_planted_session_is_left_behind_by_the_login(): void
    {
        $logins = 0;
        [$cookies] = $this->remembered($logins);
        $planted = str_repeat('p', 40);
        foreach (['now', 'later'] as $login) {
            $this->putInSession($planted, 'cart', 'the attacker\'s');
            $mine = ['example_php_session' => $planted] + $cookies;
            $id = $login === 'now'
                ? $this->touchRaw(['cookies' => $mine, 'login' => 'now'] + self::REMEMBERING)->assertOk()->json('result.id')
                : $this->bridge('POST', 'session/write', $this->closing($mine))->assertOk()->json('result.id');
            $this->assertNotSame($planted, $id);
            $this->assertFileDoesNotExist(config('session.files').'/'.$planted);
            $this->assertSame(['id' => null, 'ask' => false, 'password' => null], $this->touchUser(['example_php_session' => $planted])['user']);
        }
        $this->assertSame(2, $logins);
    }

    private const REMEMBERING = ['user' => 'web', 'client' => ['ip' => '203.0.113.7', 'user_agent' => 'Example Browser']];

    public function test_a_remembered_visitor_is_logged_in_by_the_touch_of_a_page_that_certainly_asks(): void
    {
        app('router')->pushMiddlewareToGroup('web', \Illuminate\Session\Middleware\AuthenticateSession::class);
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $user = User::query()->firstOrFail();

        $result = $this->touchRaw(['cookies' => $cookies, 'login' => 'now'] + self::REMEMBERING)->assertOk()->json('result');

        $this->assertSame(['id' => $user->id, 'ask' => false, 'password' => null], $result['user']);
        $this->assertArrayNotHasKey('held', $result);
        $this->assertNotSame($id, $result['id']);
        $this->assertFileDoesNotExist(config('session.files').'/'.$id);
        $data = $this->sessionData($result['id']);
        $this->assertSame([$user->id, 'kept', $result['token']], [$data[auth()->guard('web')->getName()], $data['cart'], $data['_token']]);
        $this->assertSame(hash_hmac('sha256', $user->getAuthPassword(), config('app.key')), $data['password_hash_web']);
        $this->assertSame(1, $logins);
    }

    public function test_a_page_that_may_ask_holds_a_remembered_visitors_session_and_the_close_logs_in(): void
    {
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $before = $this->sessionData($id);
        $this->assertArrayNotHasKey('password_hash_web', $before);
        $hash = $this->hashLaravelKeeps($cookies);

        $held = $this->touchRaw(['cookies' => $cookies, 'login' => 'later'] + self::REMEMBERING)->assertOk()->json('result');
        $this->assertSame([true, $id, User::query()->value('id'), false], [$held['held'], $held['id'], $held['user']['id'], $held['user']['ask']]);
        $this->assertSame([$before, 0], [$this->sessionData($id), $logins]);
        $this->assertArrayNotHasKey('password_hash_web', app('encrypter')->decrypt($held['kept'])['data']);
        $this->assertNotSame($held['token'], $held['next_token']);

        // The page never asked: nobody is logged in.
        $close = ['cookies' => $cookies, 'close' => true, 'flash_seen' => []];
        $plain = $this->bridge('POST', 'session/write', $close + ['ops' => [['op' => 'remembered', 'kept' => $held['kept'], 'login' => false]]])->assertOk()->json('result');
        $this->assertSame([$id, $held['token'], 0], [$plain['id'], $plain['token'], $logins]);
        $this->assertArrayNotHasKey(auth()->guard('web')->getName(), $this->sessionData($id));
        $this->assertArrayNotHasKey('password_hash_web', $this->sessionData($id));

        // It asked: now the login is written, with the password hash where Laravel's own guard keeps it.
        $done = $this->bridge('POST', 'session/write', $close + ['ops' => [['op' => 'remembered', 'kept' => $held['kept'], 'login' => true]]])->assertOk()->json('result');
        $this->assertSame([$held['next_token'], 1], [$done['token'], $logins]);
        $this->assertNotSame($id, $done['id']);
        $this->assertFileDoesNotExist(config('session.files').'/'.$id);
        $data = $this->sessionData($done['id']);
        $this->assertSame([$held['user']['id'], 'kept', $held['next_token']], [$data[auth()->guard('web')->getName()], $data['cart'], $data['_token']]);
        $this->assertSame($hash, $data['password_hash_web'] ?? null);
    }

    public function test_the_close_logs_nobody_in_whom_the_cookie_no_longer_names(): void
    {
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        config(['cognate-bridge.session.keys' => ['desk'], 'cognate-bridge.session.flash' => ['status']]);
        $login = $this->closing($cookies);
        // Another token, which every version of Laravel's guard compares: as after a logout elsewhere.
        User::query()->update(['remember_token' => str_repeat('n', 60)]);

        // What the handler wrote and flashed stays, in the session without a login.
        $wrote = [...$login['ops'], ['op' => 'put', 'key' => 'desk', 'value' => 7], ['op' => 'flash', 'values' => ['status' => 'Saved.']]];
        $done = $this->bridge('POST', 'session/write', ['ops' => $wrote] + $login)->assertOk()->json('result');
        $this->assertSame([$id, 0], [$done['id'], $logins]);
        $data = $this->sessionData($id);
        $this->assertSame([7, 'Saved.', 'kept', ['status']], [$data['desk'], $data['status'], $data['cart'], $data['_flash']['old']]);
        $this->assertArrayNotHasKey(auth()->guard('web')->getName(), $data);
        $guest = $this->touchRaw(['cookies' => $cookies, 'login' => 'later'] + self::REMEMBERING)->assertOk()->json('result');
        $this->assertSame(['id' => null, 'ask' => false, 'password' => null], $guest['user']);
        $this->assertArrayNotHasKey('held', $guest);

        $this->bridge('POST', 'session/write', ['close' => false] + $login)->assertStatus(400);
        $this->bridge('POST', 'session/write', ['ops' => [['op' => 'remembered', 'login' => true]]] + $login)->assertStatus(400);
        $this->bridge('POST', 'session/write', ['ops' => [['op' => 'pull_intended'], $login['ops'][0]]] + $login)->assertStatus(400);
        foreach ([['login' => 'soon'], ['login' => 'now', 'hold' => true]] as $wrong) {
            $this->touchRaw(['cookies' => $cookies] + $wrong + self::REMEMBERING)->assertStatus(400);
        }
        $this->touchRaw(['cookies' => $cookies, 'login' => 'now'])->assertStatus(400);
    }

    public function test_the_database_handler_logs_a_remembered_visitor_in_once_and_the_answer_does_not_follow(): void
    {
        $this->sessionsTable();
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $user = User::query()->value('id');

        $result = $this->touchRaw(['cookies' => $cookies])->assertOk()->json('result');
        $row = DB::table('sessions')->where('id', $id)->first();
        $this->assertSame([$id, $user, 1], [$result['id'], (int) $row?->user_id, $logins]);
        $this->assertArrayNotHasKey(auth()->guard('web')->getName(), unserialize(base64_decode($row->payload)));

        // Asked for in the page, the login is the close's, once.
        $done = $this->bridge('POST', 'session/write', $this->closing($cookies))->assertOk()->json('result');
        $this->assertSame([null, $user, 2], [DB::table('sessions')->where('id', $id)->first(), (int) DB::table('sessions')->where('id', $done['id'])->value('user_id'), $logins]);
    }

    private function touchUser(array|\stdClass $cookies, bool $end = false): array
    {
        return $this->touchRaw(['cookies' => $cookies, 'previous' => null, 'user' => 'web', 'client' => ['ip' => '203.0.113.7', 'user_agent' => 'Example Browser']] + ($end ? ['end' => true] : []))->assertOk()->json('result');
    }

    private function putInSession(string $id, string $key, ?string $value): void
    {
        $store = clone app('session')->driver();
        $store->flush();
        $store->setId($id);
        $store->start();
        $value === null ? $store->forget($key) : $store->put($key, $value);
        $store->save();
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

    public function test_a_held_touch_saves_nothing_and_the_close_saves_once_with_the_flash(): void
    {
        config(['cognate-bridge.session.flash' => ['status'], 'cognate-bridge.session.keys' => ['desk']]);
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $this->flashStatus($cookies, 'first');
        $before = $this->sessionData($id);
        $held = $this->touchRaw(['cookies' => $cookies, 'hold' => true])->assertOk()->json('result');
        $this->assertSame([$id, $before['_token']], [$held['id'], $held['token']]);
        $this->assertSame($before, $this->sessionData($id));

        $written = $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'close' => true, 'previous' => ['url' => 'http://localhost/desk', 'route' => null], 'ops' => [
            ['op' => 'put', 'key' => 'desk', 'value' => 7],
            ['op' => 'input', 'values' => ['title' => 'Hello']],
            ['op' => 'errors', 'bag' => 'default', 'values' => ['title' => ['Too long.']]],
            ['op' => 'flash', 'values' => ['status' => 'second']],
        ]])->assertOk()->json('result');
        $this->assertSame(['cookie' => null, 'id' => $id, 'token' => $before['_token']], $written);
        $data = $this->sessionData($id);
        $this->assertSame([7, 'second', ['title' => 'Hello'], 'http://localhost/desk'], [$data['desk'], $data['status'], $data['_old_input'], $data['_previous']['url']]);
        // Aged once, as one request of PHP's ages it.
        $this->assertSame([], $data['_flash']['new']);
        $this->assertEqualsCanonicalizing(['_old_input', 'errors', 'status'], $data['_flash']['old']);

        // The next page is told what it asked for, once.
        $asked = ['cookies' => $cookies, 'flash' => ['status', '_old_input', 'errors']];
        $this->assertSame(
            ['status' => 'second', '_old_input' => ['title' => 'Hello'], 'errors' => ['default' => ['title' => ['Too long.']]]],
            $this->touchRaw($asked)->assertOk()->json('result.flash'),
        );
        $this->assertSame([], $this->touchRaw($asked)->assertOk()->json('result.flash'));
        // A close with nothing to write is a save too; a plain write still needs something.
        $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'close' => true, 'ops' => []])->assertOk()->assertJsonPath('result.id', $id);
        $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'ops' => []])->assertStatus(400);
    }

    public function test_a_close_ages_only_the_flash_its_own_touch_saw(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $this->flashStatus($cookies, 'for this request');
        $seen = $this->touchRaw(['cookies' => $cookies, 'hold' => true])->assertOk()->json('result.flash_seen');
        $this->assertSame(['status'], $seen);

        // Another request ends in between and flashes for the page it redirects to.
        $store = clone app('session')->driver();
        $store->setId($id);
        $store->start();
        $store->flash('note', 'for the other page');
        $store->save();

        $close = ['cookies' => $cookies, 'close' => true, 'ops' => [], 'flash_seen' => $seen];
        $this->bridge('POST', 'session/write', $close)->assertOk();
        $data = $this->sessionData($id);
        $this->assertSame('for the other page', $data['note']);
        $this->assertEquals(['old' => ['note'], 'new' => []], $data['_flash']);
        $this->assertArrayNotHasKey('status', $data);

        $this->bridge('POST', 'session/write', ['flash_seen' => ['note']] + $close)->assertOk();
        $this->assertArrayNotHasKey('note', $this->sessionData($id));
        $this->bridge('POST', 'session/write', ['flash_seen' => 'note'] + $close)->assertStatus(400);
    }

    public function test_a_held_touch_refuses_a_key_the_close_would_refuse(): void
    {
        config(['cognate-bridge.session.flash' => ['status'], 'cognate-bridge.session.keys' => ['desk']]);
        $cookies = $this->login();
        $held = ['cookies' => $cookies, 'hold' => true];

        $this->touchRaw($held + ['writes' => ['desk'], 'flashes' => ['status']])->assertOk();
        foreach ([['writes' => ['desk', 'chair']], ['flashes' => ['status', 'desk']], ['flashes' => ['url']]] as $keys) {
            $this->touchRaw($held + $keys)->assertStatus(403)->assertJsonPath('error.code', 'session_key_not_allowed');
        }
        $this->touchRaw(['cookies' => $cookies, 'writes' => ['desk']])->assertStatus(400);
    }

    public function test_a_session_with_nothing_to_hold_is_saved_by_the_touch(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $page = ['url' => 'http://localhost/desk', 'route' => 'desk'];
        $ask = ['cookies' => $cookies, 'previous' => $page, 'hold' => true];
        $both = $ask + ['hold_for' => ['flash', 'previous']];
        $flash = $ask + ['hold_for' => ['flash']];

        // The page before this one is another: held, and nothing is changed.
        $before = $this->sessionData($id);
        $held = $this->touchRaw($both)->assertOk()->json('result');
        $this->assertArrayNotHasKey('released', $held);
        $this->assertSame([], $held['flash_seen']);
        $this->assertSame($before, $this->sessionData($id));

        // The browser named that page itself, or it is this one: saved, as by a touch that holds nothing.
        foreach ([$flash, $both] as $body) {
            $saved = $this->touchRaw($body)->assertOk()->json('result');
            $this->assertSame([true, $id, $before['_token']], [$saved['released'], $saved['id'], $saved['token']]);
            $this->assertArrayNotHasKey('flash_seen', $saved);
            $this->assertSame('http://localhost/desk', $this->sessionData($id)['_previous']['url']);
        }

        // A flash is held whatever the page before was, for the request that may still go to PHP.
        $this->flashStatus($cookies, 'for this request');
        $before = $this->sessionData($id);
        foreach ([$flash, $both] as $body) {
            $held = $this->touchRaw($body)->assertOk()->json('result');
            $this->assertArrayNotHasKey('released', $held);
            $this->assertSame([['status'], true], [$held['flash_seen'], $held['flash_consumed']]);
            $this->assertSame($before, $this->sessionData($id));
        }
        // Without `hold_for` it is held as before, and says nothing of it.
        $this->touchRaw(['cookies' => $cookies])->assertOk();
        $before = $this->sessionData($id);
        $this->assertArrayNotHasKey('released', $this->touchRaw($ask)->assertOk()->json('result'));
        $this->assertSame($before, $this->sessionData($id));

        // A new session has nothing, and PHP won't get its cookie.
        $new = $this->touchRaw(['cookies' => new \stdClass] + $both)->assertOk()->json('result');
        $this->assertSame([true, true], [$new['released'], $new['started']]);
        $this->assertSame($new['token'], $this->sessionData($new['id'])['_token']);

        foreach ([['hold_for' => ['login']], ['hold_for' => 'flash'], ['hold_for' => ['a' => 'flash']], ['hold' => false, 'hold_for' => ['flash']]] as $wrong) {
            $this->touchRaw($wrong + $ask)->assertStatus(400);
        }
    }

    /** `session()->flush()` and a redirect with a flash leave a session without a token. */
    public function test_a_flash_in_a_session_without_a_token_waits_for_its_page(): void
    {
        config(['cognate-bridge.session.flash' => ['status']]);
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $flushed = ['status' => 'Signed out.', '_flash' => ['old' => ['status'], 'new' => []], '_previous' => ['url' => 'http://localhost/account']];
        $page = ['url' => 'http://localhost/desk', 'route' => 'desk'];

        foreach ([['hold_for' => ['flash']], ['hold_for' => ['flash', 'previous']], []] as $for) {
            file_put_contents(config('session.files').'/'.$id, serialize($flushed));
            $held = $this->touchRaw(['cookies' => $cookies, 'previous' => $page, 'hold' => true] + $for)->assertOk()->json('result');
            $this->assertArrayNotHasKey('released', $held);
            $this->assertSame([$id, ['status'], true], [$held['id'], $held['flash_seen'], $held['flash_consumed']]);
            // The token is in the session, with everything it had: PHP may get the request now.
            $data = $this->sessionData($id);
            $this->assertSame($held['token'], $data['_token']);
            unset($data['_token']);
            $this->assertEquals($flushed, $data);

            $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'close' => true, 'previous' => $page, 'flash_seen' => $held['flash_seen'], 'ops' => []])->assertOk()->assertJsonPath('result.token', $held['token']);
            $data = $this->sessionData($id);
            $this->assertArrayNotHasKey('status', $data);
            $this->assertSame('http://localhost/desk', $data['_previous']['url']);
        }

        // Nothing but the page before: the browser may have named it itself.
        file_put_contents(config('session.files').'/'.$id, serialize(['_previous' => $flushed['_previous']]));
        $ask = ['cookies' => $cookies, 'previous' => $page, 'hold' => true];
        $this->assertArrayNotHasKey('released', $this->touchRaw($ask + ['hold_for' => ['flash', 'previous']])->assertOk()->json('result'));
        $this->assertTrue($this->touchRaw($ask + ['hold_for' => ['flash']])->assertOk()->json('result.released'));
    }

    public function test_a_flash_left_for_the_next_request_holds_the_session_too(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        file_put_contents(config('session.files').'/'.$id, serialize(['status' => 'for the next request', '_flash' => ['old' => [], 'new' => ['status']]] + $this->sessionData($id)));

        $held = $this->touchRaw(['cookies' => $cookies, 'hold' => true, 'hold_for' => ['flash']])->assertOk()->json('result');
        $this->assertArrayNotHasKey('released', $held);
        $this->assertSame(['status'], $this->sessionData($id)['_flash']['new']);
    }

    public function test_the_visitor_a_remember_cookie_names_keeps_a_page_that_may_stop_held(): void
    {
        $logins = 0;
        [$cookies, $id] = $this->remembered($logins);
        $before = $this->sessionData($id);
        $ask = ['cookies' => $cookies, 'hold' => true, 'hold_for' => ['flash']];

        // The cookie logs its user in: in the close, or in PHP if the request goes there.
        $held = $this->touchRaw($ask + ['login' => 'later'] + self::REMEMBERING)->assertOk()->json('result');
        $this->assertTrue($held['held']);
        // Nobody asked what the cookie does, and the save may log its user in.
        $unasked = $this->touchRaw($ask + ['client' => self::REMEMBERING['client']])->assertOk()->json('result');
        foreach ([$held, $unasked] as $result) {
            $this->assertArrayNotHasKey('released', $result);
        }
        $this->assertSame([$before, 0], [$this->sessionData($id), $logins]);

        // A cookie that logs nobody in holds nothing.
        User::query()->update(['remember_token' => str_repeat('n', 60)]);
        $guest = $this->touchRaw($ask + ['login' => 'later'] + self::REMEMBERING)->assertOk()->json('result');
        $this->assertSame([true, null], [$guest['released'], $guest['user']['id']]);
    }

    public function test_the_page_a_guest_asked_for_is_kept_by_a_touch_that_holds_nothing(): void
    {
        $id = $this->touchRaw(['cookies' => new \stdClass])->assertOk()->json('result.id');
        $cookies = ['example_php_session' => $id];
        $ask = ['cookies' => $cookies, 'hold' => true, 'hold_for' => ['flash'], 'intended' => 'http://localhost/desk'] + self::REMEMBERING;

        $kept = $this->touchRaw($ask)->assertOk()->json('result');
        $this->assertSame([true, true], [$kept['released'], $kept['intended_kept']]);
        $this->assertSame('http://localhost/desk', $this->sessionData($id)['url']['intended']);

        $this->putInSession($id, 'url', null);
        file_put_contents(config('session.files').'/'.$id, serialize(['status' => 'waits', '_flash' => ['old' => ['status'], 'new' => []]] + $this->sessionData($id)));
        $held = $this->touchRaw($ask)->assertOk()->json('result');
        $this->assertFalse($held['intended_kept']);
        $this->assertArrayNotHasKey('url', $this->sessionData($id));
    }

    public function test_a_new_session_is_saved_even_when_it_is_held(): void
    {
        $held = $this->touchRaw(['cookies' => new \stdClass, 'hold' => true])->assertOk()->json('result');

        $this->assertTrue($held['started']);
        $this->assertSame($held['token'], $this->sessionData($held['id'])['_token']);
    }

    public function test_the_previous_page_and_the_intended_one_are_told_only_when_asked(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $this->putInSession($id, '_previous.url', 'http://localhost/desk');
        $this->putInSession($id, 'url.intended', 'http://localhost/keys');
        $page = ['cookies' => $cookies, 'previous' => ['url' => 'http://localhost/now', 'route' => null]];

        $plain = $this->touchRaw(['cookies' => $cookies])->assertOk()->json('result');
        $this->assertArrayNotHasKey('previous_url', $plain);
        $this->assertArrayNotHasKey('intended_url', $plain);
        // The page before this request, not this request's own, which is kept all the same.
        $told = $this->touchRaw($page + ['read_previous' => true, 'read_intended' => true])->assertOk()->json('result');
        $this->assertSame(['http://localhost/desk', 'http://localhost/keys'], [$told['previous_url'], $told['intended_url']]);
        $this->assertSame('http://localhost/now', $this->sessionData($id)['_previous']['url']);
        $this->assertSame('http://localhost/keys', $this->sessionData($id)['url']['intended']);

        $new = $this->touchRaw(['cookies' => new \stdClass, 'read_previous' => true, 'read_intended' => true])->assertOk()->json('result');
        $this->assertSame(['', ''], [$new['previous_url'], $new['intended_url']]);
        foreach (['read_previous', 'read_intended'] as $read) {
            $this->touchRaw(['cookies' => $cookies, $read => 'yes'])->assertStatus(400);
        }
    }

    public function test_the_page_a_guest_asked_for_is_kept_only_for_a_certain_guest(): void
    {
        $url = 'http://localhost/keys?a=1';
        $asked = ['client' => ['ip' => '192.0.2.7', 'user_agent' => 'Example browser'], 'user' => 'web', 'intended' => $url];
        $kept = fn (array $result): ?string => $this->sessionData($result['id'])['url']['intended'] ?? null;

        $guest = $this->touchRaw($asked + ['cookies' => new \stdClass])->assertOk()->json('result');
        $this->assertSame([true, $url], [$guest['intended_kept'], $kept($guest)]);

        // A remember-me cookie: only PHP's guard knows.
        $recaller = auth()->guard('web')->getRecallerName();
        $doubt = $this->touchRaw($asked + ['cookies' => [$recaller => '1|token|hash']])->assertOk()->json('result');
        $this->assertSame([true, false, null], [$doubt['user']['ask'], $doubt['intended_kept'], $kept($doubt)]);

        $member = $this->touchRaw($asked + ['cookies' => $this->login()])->assertOk()->json('result');
        $this->assertSame([false, null], [$member['intended_kept'], $kept($member)]);

        // The close keeps it for a held session.
        $held = $this->touchRaw($asked + ['cookies' => new \stdClass, 'hold' => true])->assertOk()->json('result');
        $this->assertSame([false, null], [$held['intended_kept'], $kept($held)]);
    }

    public function test_the_intended_page_is_kept_and_taken_by_a_close_that_leaves_the_flash(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $this->flashStatus($cookies, 'for the next page');
        $close = ['cookies' => $cookies, 'close' => true, 'flash_seen' => []];

        $this->bridge('POST', 'session/write', $close + ['ops' => [['op' => 'intended', 'url' => 'http://localhost/keys']]])->assertOk();
        $this->assertSame('http://localhost/keys', $this->sessionData($id)['url']['intended']);
        $this->assertSame('for the next page', $this->sessionData($id)['status']);
        $this->assertEquals(['old' => ['status'], 'new' => []], $this->sessionData($id)['_flash']);

        $this->bridge('POST', 'session/write', $close + ['ops' => [['op' => 'pull_intended']]])->assertOk();
        $this->assertArrayNotHasKey('intended', $this->sessionData($id)['url'] ?? []);
        foreach ([[], ['url' => ''], ['url' => ['a']]] as $url) {
            $this->bridge('POST', 'session/write', $close + ['ops' => [['op' => 'intended'] + $url]])->assertStatus(400);
        }
    }

    public function test_a_flash_that_cannot_leave_php_is_consumed_untold_and_an_unlisted_key_is_refused(): void
    {
        config(['cognate-bridge.session.flash' => ['status', 'kept']]);
        $cookies = $this->login();
        $store = clone app('session')->driver();
        $store->setId($this->decryptCookie($cookies['example_php_session']));
        $store->start();
        $store->flash('status', Carbon::now());
        $store->put('kept', 1);
        $store->save();

        foreach (['status', 'kept'] as $key) {
            $told = $this->touchRaw(['cookies' => $cookies, 'peek_flash' => true, 'flash' => [$key]])->assertOk()->json('result');
            $this->assertArrayNotHasKey('flash', $told, $key);
            $this->assertTrue($told['flash_pending'], $key);
        }
        $told = $this->touchRaw(['cookies' => $cookies, 'flash' => ['status']])->assertOk()->json('result');
        $this->assertArrayNotHasKey('flash', $told);
        $this->assertTrue($told['flash_consumed']);
        foreach (['desk', '_token', auth()->guard('web')->getName()] as $key) {
            $this->touchRaw(['cookies' => $cookies, 'flash' => [$key]])->assertStatus(403)->assertJsonPath('error.code', 'session_key_not_allowed');
            $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'ops' => [['op' => 'flash', 'values' => [$key => 1]]]])
                ->assertStatus(403)->assertJsonPath('error.code', 'session_key_not_allowed');
        }
    }

    /**
     * Logs in through the app's real login route and returns the cookies the browser would keep,
     * encrypted as they are on the wire.
     *
     * @return array<string, string>
     */
    private function login(bool $remember = false): array
    {
        User::query()->create(['name' => 'Ada Example', 'email' => 'ada@example.com', 'password' => self::PASSWORD]);
        $response = $this->call('POST', '/login', ['email' => 'ada@example.com', 'password' => self::PASSWORD, 'remember' => $remember ? '1' : '0'], [], [], ['HTTP_ACCEPT' => 'application/json']);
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
        // The driver is shared in a test: only what the session keeps counts, not what an earlier request left in it.
        $store->flush();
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
