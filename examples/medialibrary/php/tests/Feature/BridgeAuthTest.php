<?php

namespace Tests\Feature;

use App\Models\User;
use Illuminate\Encryption\Encrypter;
use Illuminate\Foundation\Testing\RefreshDatabase;
use PHPUnit\Framework\Attributes\DataProvider;
use Symfony\Component\HttpFoundation\Cookie;
use Tests\TestCase;

/**
 * POST /_cognate-bridge/auth/user: the logged-in PHP user for the cookies a browser sent to Rust, on
 * every session driver, with and without SESSION_ENCRYPT, and without touching the session.
 */
class BridgeAuthTest extends TestCase
{
    use RefreshDatabase;

    private const PASSWORD = 'example-password';

    public static function sessions(): array
    {
        $cases = [];
        foreach (['file', 'database', 'cookie'] as $driver) {
            foreach ([false, true] as $encrypt) {
                $cases[$driver.($encrypt ? ' encrypted' : '')] = [$driver, $encrypt];
            }
        }

        return $cases;
    }

    #[DataProvider('sessions')]
    public function test_the_logged_in_user_is_found_from_the_browser_cookies(string $driver, bool $encrypt): void
    {
        $this->useSessions($driver, $encrypt);
        $user = $this->user();
        $cookies = $this->login();

        $response = $this->bridge('POST', 'auth/user', ['cookies' => $cookies]);

        $response->assertOk()->assertExactJson(['ok' => true, 'result' => ['user' => [
            'type' => 'user',
            'id' => $user->id,
            'attributes' => ['name' => 'Ada Example', 'email' => 'ada@example.com'],
            'via' => 'session',
        ]]]);
    }

    #[DataProvider('sessions')]
    public function test_cookies_already_decrypted_by_laravel_rust_work_too(string $driver, bool $encrypt): void
    {
        $this->useSessions($driver, $encrypt);
        $user = $this->user();

        // A Laravel Rust route in the `web` group sees the cookies after its EncryptCookies
        // middleware decrypted them (same APP_KEY), and forwards them that way.
        $decrypted = array_map(fn (string $value) => $this->decryptCookie($value), $this->login());

        $this->bridge('POST', 'auth/user', ['cookies' => $decrypted])
            ->assertOk()->assertJsonPath('result.user.id', $user->id);
    }

    public function test_guests_get_null(): void
    {
        $this->useSessions('file', false);
        $this->user();

        $this->bridge('POST', 'auth/user', ['cookies' => new \stdClass])->assertOk()->assertExactJson(['ok' => true, 'result' => ['user' => null]]);
        $this->bridge('POST', 'auth/user', ['cookies' => ['example_php_session' => 'not-a-real-cookie']])->assertOk()->assertJsonPath('result.user', null);
        $this->bridge('POST', 'auth/user', ['cookies' => ['example_php_session' => str_repeat('a', 40)]])->assertOk()->assertJsonPath('result.user', null);

        // A logged-out session.
        $cookies = $this->login();
        $this->call('POST', '/logout', [], $cookies, [], ['HTTP_ACCEPT' => 'application/json'])->assertOk();
        $this->bridge('POST', 'auth/user', ['cookies' => $cookies])->assertOk()->assertJsonPath('result.user', null);
    }

    public function test_hidden_attributes_never_cross_even_when_listed(): void
    {
        $this->useSessions('file', false);
        config(['cognate-bridge.auth.attributes' => ['name', 'password', 'remember_token']]);
        $this->user();

        $response = $this->bridge('POST', 'auth/user', ['cookies' => $this->login()]);

        $response->assertOk()->assertJsonPath('result.user.attributes', ['name' => 'Ada Example']);
        $this->assertStringNotContainsString('$2y$', (string) $response->getContent());
    }

    public function test_a_session_with_an_outdated_password_hash_is_a_guest(): void
    {
        $this->useSessions('file', false);
        $user = $this->user();
        $cookies = $this->login();
        // AuthenticateSession (auth.session) stores the password hash in the session.
        $this->call('GET', '/whoami', [], $cookies, [], ['HTTP_ACCEPT' => 'application/json'])->assertJsonPath('user', $user->id);
        $this->bridge('POST', 'auth/user', ['cookies' => $cookies])->assertJsonPath('result.user.id', $user->id);

        $user->forceFill(['password' => 'a-new-password'])->save();

        $this->bridge('POST', 'auth/user', ['cookies' => $cookies])->assertOk()->assertJsonPath('result.user', null);
    }

    public function test_reading_the_user_does_not_change_the_session(): void
    {
        $this->useSessions('file', false);
        $this->user();
        $cookies = $this->login();
        $id = $this->decryptCookie($cookies['example_php_session']);
        $path = config('session.files').'/'.$id;
        // A flash message waiting for the next PHP page must survive any number of Rust requests.
        $data = unserialize(file_get_contents($path));
        $data['_flash'] = ['new' => ['status'], 'old' => []];
        $data['status'] = 'Saved!';
        file_put_contents($path, serialize($data));
        $before = file_get_contents($path);
        clearstatcache();
        $mtime = filemtime($path);
        sleep(1);

        $this->bridge('POST', 'auth/user', ['cookies' => $cookies])->assertOk();
        $this->bridge('POST', 'auth/user', ['cookies' => $cookies])->assertOk();

        clearstatcache();
        $this->assertSame($before, file_get_contents($path));
        $this->assertSame($mtime, filemtime($path));
    }

    #[DataProvider('sessions')]
    public function test_a_remember_me_cookie_alone_finds_the_user_without_logging_in(string $driver, bool $encrypt): void
    {
        $this->useSessions($driver, $encrypt);
        $user = $this->user();
        $cookies = $this->login(remember: true);
        $recaller = $this->recallerName();
        $this->assertArrayHasKey($recaller, $cookies);
        $token = $user->fresh()->remember_token;
        $sessions = glob(config('session.files').'/*') ?: [];

        // The session expired (the browser dropped its cookie); the remember cookie is left.
        $remembered = [$recaller => $cookies[$recaller]];
        $this->bridge('POST', 'auth/user', ['cookies' => $remembered])
            ->assertOk()->assertJsonPath('result.user.id', $user->id)->assertJsonPath('result.user.via', 'remember');
        // Already decrypted by Laravel Rust's EncryptCookies (same APP_KEY): `id|token|hash`.
        $this->bridge('POST', 'auth/user', ['cookies' => [$recaller => $this->decryptCookie($cookies[$recaller])]])
            ->assertOk()->assertJsonPath('result.user.id', $user->id);

        // Nothing was logged in: no session was written, the token wasn't cycled.
        $this->assertSame($sessions, glob(config('session.files').'/*') ?: []);
        $this->assertSame($token, $user->fresh()->remember_token);

        // A session with the user wins, and says so.
        $this->bridge('POST', 'auth/user', ['cookies' => $cookies])->assertJsonPath('result.user.via', 'session');
    }

    public function test_a_forged_or_outdated_remember_me_cookie_is_a_guest(): void
    {
        $this->useSessions('file', false);
        $user = $this->user();
        $cookies = $this->login(remember: true);
        $recaller = $this->recallerName();
        [$id, $token, $hash] = explode('|', $this->decryptCookie($cookies[$recaller]), 3);

        foreach ([
            $id.'|'.str_repeat('x', 60).'|'.$hash,      // another token
            ($user->id + 1).'|'.$token.'|'.$hash,          // another user
            $id.'|'.$token.'|'.str_repeat('0', 64),      // another password hash
            $id.'|'.$token,                                 // missing the hash
            'not-a-recaller',
        ] as $value) {
            $this->bridge('POST', 'auth/user', ['cookies' => [$recaller => $value]])->assertOk()->assertJsonPath('result.user', null);
        }
        // Encrypted under another APP_KEY.
        $other = new Encrypter(random_bytes(32), 'AES-256-CBC');
        $this->bridge('POST', 'auth/user', ['cookies' => [$recaller => $other->encrypt($recaller.'|'.$id.'|'.$token.'|'.$hash, false)]])
            ->assertOk()->assertJsonPath('result.user', null);

        // The password changed: the cookie's hash no longer matches.
        $user->forceFill(['password' => 'a-new-password'])->save();
        $this->bridge('POST', 'auth/user', ['cookies' => [$recaller => $cookies[$recaller]]])->assertOk()->assertJsonPath('result.user', null);
    }

    public function test_only_allowed_guards_can_be_asked_for(): void
    {
        $this->useSessions('file', false);

        $this->bridge('POST', 'auth/user', ['cookies' => new \stdClass, 'guard' => 'admin'])
            ->assertStatus(403)->assertJsonPath('error.code', 'guard_not_allowed');
    }

    private function useSessions(string $driver, bool $encrypt): void
    {
        $directory = sys_get_temp_dir().'/cognate-example-sessions-'.bin2hex(random_bytes(4));
        mkdir($directory, 0777, true);
        config([
            'session.driver' => $driver,
            'session.encrypt' => $encrypt,
            'session.files' => $directory,
            'session.cookie' => 'example_php_session',
        ]);
    }

    private function user(): User
    {
        return User::query()->create(['name' => 'Ada Example', 'email' => 'ada@example.com', 'password' => self::PASSWORD]);
    }

    /**
     * Logs in through the app's real login route and returns the cookies the browser would keep,
     * encrypted as they are on the wire.
     *
     * @return array<string, string>
     */
    private function login(bool $remember = false): array
    {
        $response = $this->call('POST', '/login', ['email' => 'ada@example.com', 'password' => self::PASSWORD, 'remember' => $remember ? '1' : '0'], [], [], ['HTTP_ACCEPT' => 'application/json']);
        $response->assertOk();

        $cookies = [];
        foreach ($response->headers->getCookies() as $cookie) {
            /** @var Cookie $cookie */
            if ($cookie->getName() === 'XSRF-TOKEN' || $cookie->getValue() === null || $cookie->getValue() === '') {
                continue;
            }
            if ($cookie->getExpiresTime() !== 0 && $cookie->getExpiresTime() < time()) {
                continue;
            }
            $cookies[$cookie->getName()] = $cookie->getValue();
        }
        $this->assertArrayHasKey('example_php_session', $cookies);

        return $cookies;
    }

    private function recallerName(): string
    {
        return auth()->guard('web')->getRecallerName();
    }

    private function decryptCookie(string $value): string
    {
        /** @var Encrypter $encrypter */
        $encrypter = app('encrypter');
        $plain = $encrypter->decrypt($value, false);

        return substr($plain, strpos($plain, '|') + 1);
    }
}
