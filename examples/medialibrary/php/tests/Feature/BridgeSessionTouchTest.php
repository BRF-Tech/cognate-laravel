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

        // Without one in the session, PHP itself decides.
        $this->putInSession($id, 'password_hash_web', null);
        $this->assertSame(['id' => null, 'ask' => true, 'password' => null], $this->touchUser($cookies)['user']);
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
        $this->assertSame(['id' => null, 'ask' => false, 'password' => null], $this->touchUser($cookies, true)['user']);
    }

    public function test_a_guard_that_is_not_listed_and_a_body_without_the_visitor_are_refused(): void
    {
        $body = ['cookies' => new \stdClass, 'previous' => null];
        $this->touchRaw($body + ['user' => 'admin', 'client' => ['ip' => null, 'user_agent' => '']])->assertStatus(403);
        $this->touchRaw($body + ['user' => 'web'])->assertStatus(400);
        $this->touchRaw($body + ['user' => 'web', 'client' => ['ip' => 'nowhere', 'user_agent' => '']])->assertStatus(400);
    }

    public function test_the_database_sessions_row_keeps_the_visitor_and_not_the_bridge(): void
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
        $cookies = $this->login();

        $result = $this->touchUser($cookies);

        $row = DB::table('sessions')->where('id', $result['id'])->first();
        $this->assertSame([$result['user']['id'], '203.0.113.7', 'Example Browser'], [(int) $row->user_id, $row->ip_address, $row->user_agent]);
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
