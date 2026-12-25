<?php

namespace Tests\Feature;

use App\Models\User;
use Illuminate\Encryption\Encrypter;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Cognate\Bridge\Signer;
use Symfony\Component\HttpFoundation\Cookie;
use Tests\TestCase;

/**
 * POST /_cognate-bridge/session/write: the Rust app writes the PHP session the browser's cookies name,
 * only under the keys cognate-bridge.session.keys lists, saved once, with PHP's session cookie
 * back when the session's ID changed.
 */
class BridgeSessionWriteTest extends TestCase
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
            'cognate-bridge.session.keys' => ['shift_desk', 'shift_note'],
        ]);
    }

    public function test_an_allowed_key_is_put_and_forgotten_in_the_browsers_session(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);

        $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'ops' => [
            ['op' => 'put', 'key' => 'shift_desk', 'value' => ['desk' => 7, 'tags' => ['night', 'remote']]],
            ['op' => 'put', 'key' => 'shift_note', 'value' => 'on call'],
        ]])->assertOk()->assertExactJson(['ok' => true, 'result' => ['cookie' => null]]);

        $data = $this->sessionData($id);
        $this->assertSame(['desk' => 7, 'tags' => ['night', 'remote']], $data['shift_desk']);
        $this->assertSame('on call', $data['shift_note']);
        // The login's user is still there: the write changed only its own keys.
        $this->assertArrayHasKey(auth()->guard('web')->getName(), $data);

        $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'ops' => [
            ['op' => 'forget', 'keys' => ['shift_desk', 'shift_note']],
        ]])->assertOk()->assertJsonPath('result.cookie', null);

        $data = $this->sessionData($id);
        $this->assertArrayNotHasKey('shift_desk', $data);
        $this->assertArrayNotHasKey('shift_note', $data);
    }

    public function test_a_key_the_allow_list_does_not_name_refuses_the_whole_write(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $before = $this->sessionData($id);

        $guardKey = auth()->guard('web')->getName();
        foreach ([
            [['op' => 'put', 'key' => 'shift_desk', 'value' => 1], ['op' => 'forget', 'keys' => [$guardKey]]],
            [['op' => 'put', 'key' => 'shift_*', 'value' => 1]],
            [['op' => 'put', 'key' => '_token', 'value' => 'x']],
        ] as $ops) {
            $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'ops' => $ops])
                ->assertStatus(403)->assertJsonPath('error.code', 'session_key_not_allowed');
        }

        // Nothing was written, not even the allowed key before the refused one.
        $this->assertSame($before, $this->sessionData($id));
    }

    public function test_values_are_plain_and_capped(): void
    {
        $cookies = $this->login();
        config(['cognate-bridge.session.max_value' => 32]);

        $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'ops' => [
            ['op' => 'put', 'key' => 'shift_note', 'value' => str_repeat('x', 64)],
        ]])->assertStatus(413)->assertJsonPath('error.code', 'session_value_too_large');
        $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'ops' => [
            ['op' => 'regenerate', 'destroy' => 'yes'],
        ]])->assertStatus(400);
        $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'ops' => [
            ['op' => 'flush'],
        ]])->assertStatus(400);
        $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'ops' => []])->assertStatus(400);
    }

    public function test_the_save_at_the_end_of_a_request_has_no_limit_php_does_not_have(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        config(['cognate-bridge.session.max_value' => 32, 'cognate-bridge.session.max_flash' => 32, 'cognate-bridge.max_body' => 1024]);

        $deep = 'leaf';
        for ($i = 0; $i < 100; $i++) {
            $deep = ['in' => $deep];
        }
        $puts = array_fill(0, 101, ['op' => 'put', 'key' => 'shift_desk', 'value' => 7]);
        $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'close' => true, 'ops' => [
            ...$puts,
            ['op' => 'put', 'key' => 'shift_note', 'value' => str_repeat('x', 2048)],
            ['op' => 'input', 'values' => ['title' => str_repeat('y', 2048), 'deep' => $deep]],
        ]])->assertOk();

        $data = $this->sessionData($id);
        $this->assertSame([7, 2048], [$data['shift_desk'], strlen($data['shift_note'])]);
        $this->assertSame($deep, $data['_old_input']['deep']);
    }

    public function test_a_refused_forms_input_is_kept_without_what_the_exception_handler_never_flashes(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        app(\Illuminate\Contracts\Debug\ExceptionHandler::class)->dontFlash(['pin', 'card.cvc']);
        $input = ['title' => 'Hello', 'pin' => '1234', 'password' => 'secret', 'card' => ['name' => 'Ada', 'cvc' => '999']];

        foreach ([
            [[], ['title' => 'Hello', 'card' => ['name' => 'Ada']]],
            // Left out by the caller already, which found it under the key with the dot.
            [['card.cvc'], ['title' => 'Hello', 'card' => ['name' => 'Ada', 'cvc' => '999']]],
            [null, $input],
        ] as [$refused, $kept]) {
            $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'close' => true, 'ops' => [
                ['op' => 'input', 'values' => $input] + ($refused === null ? [] : ['refused' => $refused]),
            ]])->assertOk();
            $this->assertSame($kept, $this->sessionData($id)['_old_input']);
        }
    }

    public function test_regenerating_gives_a_new_id_and_the_cookie_php_would_set(): void
    {
        $cookies = $this->login();
        $old = $this->decryptCookie($cookies['example_php_session']);

        $response = $this->bridge('POST', 'session/write', ['cookies' => $cookies, 'ops' => [
            ['op' => 'put', 'key' => 'shift_desk', 'value' => 3],
            ['op' => 'regenerate', 'destroy' => true],
        ]])->assertOk();

        $cookie = $response->json('result.cookie');
        $this->assertSame('example_php_session', $cookie['name']);
        $parsed = Cookie::fromString($cookie['header']);
        $new = $parsed->getValue();
        $this->assertSame('example_php_session', $parsed->getName());
        $this->assertMatchesRegularExpression('/^[A-Za-z0-9]{40}$/', $new);
        $this->assertNotSame($old, $new);
        $this->assertTrue($parsed->isHttpOnly());
        $this->assertSame('/', $parsed->getPath());
        $this->assertSame('lax', $parsed->getSameSite());
        $this->assertGreaterThan(time(), $parsed->getExpiresTime());

        // The data moved to the new ID, with the put; the old session is gone (destroy).
        $data = $this->sessionData($new);
        $this->assertSame(3, $data['shift_desk']);
        $this->assertArrayHasKey(auth()->guard('web')->getName(), $data);
        $this->assertFileDoesNotExist(config('session.files').'/'.$old);
    }

    public function test_without_a_session_a_forget_does_nothing_and_a_put_starts_one(): void
    {
        $files = glob(config('session.files').'/*') ?: [];

        $this->bridge('POST', 'session/write', ['cookies' => new \stdClass, 'ops' => [
            ['op' => 'forget', 'keys' => ['shift_desk']],
        ]])->assertOk()->assertJsonPath('result.cookie', null);
        $this->assertSame($files, glob(config('session.files').'/*') ?: []);

        $response = $this->bridge('POST', 'session/write', ['cookies' => new \stdClass, 'ops' => [
            ['op' => 'put', 'key' => 'shift_note', 'value' => 'first'],
        ]])->assertOk();
        $id = Cookie::fromString($response->json('result.cookie.header'))->getValue();
        $this->assertSame('first', $this->sessionData($id)['shift_note']);
    }

    public function test_cookies_already_decrypted_by_laravel_rust_name_the_same_session(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);

        $this->bridge('POST', 'session/write', ['cookies' => ['example_php_session' => $id], 'ops' => [
            ['op' => 'put', 'key' => 'shift_note', 'value' => 'plain'],
        ]])->assertOk()->assertJsonPath('result.cookie', null);

        $this->assertSame('plain', $this->sessionData($id)['shift_note']);
    }

    public function test_a_bad_signature_a_stale_timestamp_and_a_replayed_nonce_are_refused(): void
    {
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $before = $this->sessionData($id);
        $body = ['cookies' => $cookies, 'ops' => [['op' => 'put', 'key' => 'shift_note', 'value' => 'x']]];

        // Signed with another key.
        $this->bridge('POST', 'session/write', $body, key: 'base64:'.base64_encode(random_bytes(32)))->assertStatus(401);
        // Two minutes old (the window is 30 s).
        $this->bridge('POST', 'session/write', $body, timestamp: time() - 120)->assertStatus(401);
        // Signed for another endpoint.
        $this->bridge('POST', 'session/write', $body, signedEndpoint: 'auth/user')->assertStatus(401);
        $this->assertSame($before, $this->sessionData($id));

        // The same signed request twice: the nonce is accepted once.
        $content = json_encode($body, JSON_THROW_ON_ERROR);
        $timestamp = (string) time();
        $nonce = bin2hex(random_bytes(16));
        $signature = Signer::sign(Signer::deriveKey((string) config('app.key')), Signer::requestPayload('POST', 'session/write', $timestamp, $nonce, $content));
        $headers = ['X-Cognate-Bridge-Timestamp' => $timestamp, 'X-Cognate-Bridge-Nonce' => $nonce, 'X-Cognate-Bridge-Signature' => $signature];
        $this->unsigned('POST', 'session/write', $content, $headers)->assertOk();
        $this->unsigned('POST', 'session/write', $content, $headers)->assertStatus(401);
    }

    public function test_the_cookie_session_driver_is_refused(): void
    {
        config(['session.driver' => 'cookie']);

        $this->bridge('POST', 'session/write', ['cookies' => new \stdClass, 'ops' => [
            ['op' => 'put', 'key' => 'shift_note', 'value' => 'x'],
        ]])->assertStatus(500)->assertJsonPath('error.code', 'session_driver_unsupported');
    }

    public function test_a_replay_act_as_is_refused_outside_a_replay_copy(): void
    {
        $this->bridge('POST', 'auth/user', ['cookies' => new \stdClass, 'replay' => ['act_as' => 'web:1', 'token' => str_repeat('a', 64)]])
            ->assertStatus(403)->assertJsonPath('error.code', 'replay_not_allowed');
    }

    public function test_a_replay_copy_answers_the_act_as_with_its_own_token_only(): void
    {
        $user = User::query()->create(['name' => 'Ada Example', 'email' => 'ada@example.com', 'password' => self::PASSWORD]);
        $token = str_repeat('b', 64);
        // What DiffServiceProvider binds in a replay copy (`.cognate-diff-replay`'s token).
        $this->app->bind(\Cognate\Diff\ActAs::class, static fn () => new \Cognate\Diff\ActAs($token));

        $this->bridge('POST', 'auth/user', ['cookies' => new \stdClass, 'replay' => ['act_as' => 'web:'.$user->id, 'token' => $token]])
            ->assertOk()->assertJsonPath('result.user.id', $user->id)->assertJsonPath('result.user.via', 'replay');
        $this->bridge('POST', 'auth/user', ['cookies' => new \stdClass, 'replay' => ['act_as' => 'web:'.$user->id, 'token' => str_repeat('c', 64)]])
            ->assertStatus(403)->assertJsonPath('error.code', 'replay_not_allowed');
        // Only on the guard asked about.
        $this->bridge('POST', 'auth/user', ['cookies' => new \stdClass, 'guard' => 'web', 'replay' => ['act_as' => 'admin:'.$user->id, 'token' => $token]])
            ->assertStatus(400);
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

    private function decryptCookie(string $value): string
    {
        /** @var Encrypter $encrypter */
        $encrypter = app('encrypter');
        $plain = $encrypter->decrypt($value, false);

        return substr($plain, strpos($plain, '|') + 1);
    }
}
