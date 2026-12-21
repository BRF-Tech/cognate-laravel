<?php

/**
 * Cognate for Laravel: compatibility kit, Laravel PHP side.
 *
 *   php cognate-compat.php generate [DIR]   Write the Laravel PHP fixtures (default: ../fixtures/php)
 *   php cognate-compat.php verify [DIR]     Check the Laravel Rust fixtures (default: ../fixtures/rust)
 *
 * Every value is produced and checked by Laravel's own classes: Encrypter, the EncryptCookies
 * middleware, BcryptHasher / Argon hashers, the session Store / EncryptedStore with the file
 * handler, and SessionGuard. No Laravel application is booted; the classes are wired the way
 * Laravel's service providers wire them.
 *
 * The autoloader is COGNATE_COMPAT_AUTOLOAD, or vendor/autoload.php next to this file.
 * The keys come from ../keys.json: test-only keys, never real ones.
 */

declare(strict_types=1);

use Composer\InstalledVersions;
use Illuminate\Auth\GenericUser;
use Illuminate\Auth\SessionGuard;
use Illuminate\Contracts\Auth\Authenticatable;
use Illuminate\Contracts\Auth\UserProvider;
use Illuminate\Cookie\Middleware\EncryptCookies;
use Illuminate\Encryption\Encrypter;
use Illuminate\Filesystem\Filesystem;
use Illuminate\Hashing\Argon2IdHasher;
use Illuminate\Hashing\ArgonHasher;
use Illuminate\Hashing\BcryptHasher;
use Illuminate\Http\Request;
use Illuminate\Session\EncryptedStore;
use Illuminate\Session\FileSessionHandler;
use Illuminate\Session\Store;
use Symfony\Component\HttpFoundation\Cookie;
use Symfony\Component\HttpFoundation\Response;

require getenv('COGNATE_COMPAT_AUTOLOAD') ?: __DIR__.'/vendor/autoload.php';

// Unexpected notices and warnings are bugs: turn them into exceptions. Calls that are expected to
// warn (unserialize() on JSON) are wrapped in quietly(); the framework's own @-suppressed calls
// (Store::readFromHandler) stay quiet because @ lowers error_reporting().
set_error_handler(static function (int $severity, string $message, string $file, int $line): bool {
    if (($severity & error_reporting() & (E_WARNING | E_NOTICE | E_USER_WARNING | E_USER_NOTICE)) === 0) {
        return false;
    }

    throw new ErrorException($message, 0, $severity, $file, $line);
});

const CIPHERS = ['aes-256-cbc', 'aes-128-cbc', 'aes-256-gcm', 'aes-128-gcm'];
const PLAINTEXTS = [
    'ascii' => 'Hello from Laravel',
    'utf8' => 'Türkçe: ğüşıöç İĞÜŞÖÇ, emoji 🚀',
    'empty' => '',
    'json-like' => '{"a":"b/c","d":[1,2]}',
];
const SESSION_COOKIE = 'laravel_session';
const COOKIES = ['theme' => 'dark', 'locale' => 'tr-TR ğüşıöç İĞÜŞÖÇ'];
const PASSWORD = 'correct horse battery staple';
const UNICODE_PASSWORD = 'Türkçe parola ğüşıöç';
const USER_ID = 42;
const RUST_USER_KEY = '_auth.web.id';

function plaintexts(): array
{
    return PLAINTEXTS + ['long' => str_repeat('0123456789abcdef', 64)];
}

function compatDir(): string
{
    return dirname(__DIR__);
}

function keys(): array
{
    return json_decode(file_get_contents(compatDir().'/keys.json'), true, flags: JSON_THROW_ON_ERROR);
}

function keyPair(string $cipher): array
{
    return keys()[str_starts_with($cipher, 'aes-128') ? 'aes-128' : 'aes-256'];
}

/** The key bytes of an APP_KEY value, as EncryptionServiceProvider::parseKey() decodes it. */
function rawKey(string $key): string
{
    return str_starts_with($key, 'base64:') ? base64_decode(substr($key, 7), true) : $key;
}

/** The encrypter an app with this APP_KEY (and APP_PREVIOUS_KEYS) gets from EncryptionServiceProvider. */
function encrypter(string $cipher, string $key, array $previousKeys = []): Encrypter
{
    return (new Encrypter(rawKey($key), $cipher))->previousKeys(array_map('rawKey', $previousKeys));
}

function appEncrypter(string $cipher = 'aes-256-cbc'): Encrypter
{
    $pair = keyPair($cipher);

    return encrypter($cipher, $pair['current'], [$pair['previous']]);
}

function producer(): array
{
    return [
        'side' => 'php',
        'framework' => 'illuminate/encryption',
        'version' => InstalledVersions::getPrettyVersion('illuminate/encryption'),
        'runtime' => 'PHP '.PHP_VERSION,
    ];
}

function writeJson(string $path, array $data): void
{
    if (! is_dir(dirname($path))) {
        mkdir(dirname($path), 0777, true);
    }
    file_put_contents($path, json_encode($data, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n");
}

function readJson(string $path): array
{
    if (! is_file($path)) {
        throw new RuntimeException("{$path} is missing: run `cargo run -p cognate-compat -- generate` first");
    }

    return json_decode(file_get_contents($path), true, flags: JSON_THROW_ON_ERROR);
}

/** Run a call that is expected to raise a PHP warning; returns [result, warning message or null]. */
function quietly(callable $callback): array
{
    $warning = null;
    set_error_handler(static function (int $severity, string $message) use (&$warning): bool {
        $warning = $message;

        return true;
    });
    try {
        return [$callback(), $warning];
    } finally {
        restore_error_handler();
    }
}

/** Send cookies through the EncryptCookies middleware as response cookies; returns name => Set-Cookie header. */
function encryptCookies(Encrypter $encrypter, array $cookies): array
{
    $response = (new EncryptCookies($encrypter))->handle(Request::create('/'), static function () use ($cookies) {
        $response = new Response('ok');
        foreach ($cookies as $name => $value) {
            $response->headers->setCookie(Cookie::create($name, $value, 0, '/', null, false, true, false, Cookie::SAMESITE_LAX));
        }

        return $response;
    });

    $headers = [];
    foreach ($response->headers->getCookies() as $cookie) {
        $headers[$cookie->getName()] = (string) $cookie;
    }

    return $headers;
}

/**
 * Send a Cookie header through the EncryptCookies middleware; returns the cookies the route sees.
 *
 * $pairs are name => value exactly as the browser returns them from Set-Cookie. PHP's SAPI decodes
 * Cookie header values with php_raw_url_decode() (main/php_variables.c), so rawurldecode() here.
 */
function decryptCookies(Encrypter $encrypter, array $pairs): array
{
    $request = Request::create('/', 'GET', [], array_map('rawurldecode', $pairs));
    $seen = [];
    (new EncryptCookies($encrypter))->handle($request, static function (Request $request) use (&$seen) {
        $seen = $request->cookies->all();

        return new Response('ok');
    });

    return $seen;
}

/** The name=value pair of a Set-Cookie header. */
function cookiePair(string $setCookie): array
{
    [$pair] = explode(';', $setCookie, 2);

    return explode('=', trim($pair), 2);
}

function userProvider(): UserProvider
{
    return new class implements UserProvider
    {
        public function retrieveById($identifier)
        {
            return null;
        }

        public function retrieveByToken($identifier, #[\SensitiveParameter] $token)
        {
            return null;
        }

        public function updateRememberToken(Authenticatable $user, #[\SensitiveParameter] $token)
        {
        }

        public function retrieveByCredentials(#[\SensitiveParameter] array $credentials)
        {
            return null;
        }

        public function validateCredentials(Authenticatable $user, #[\SensitiveParameter] array $credentials)
        {
            return false;
        }

        public function rehashPasswordIfRequired(Authenticatable $user, #[\SensitiveParameter] array $credentials, bool $force = false)
        {
        }
    };
}

/** The web guard as AuthManager::createSessionDriver() builds it. */
function sessionGuard(Store $session): SessionGuard
{
    return new SessionGuard('web', userProvider(), $session, hashKey: keyPair('aes-256-cbc')['current']);
}

function sessionStore(string $directory, bool $encrypted, string $serialization, ?string $id = null): Store
{
    $handler = new FileSessionHandler(new Filesystem, $directory, 120);

    return $encrypted
        ? new EncryptedStore(SESSION_COOKIE, $handler, appEncrypter(), $id, $serialization)
        : new Store(SESSION_COOKIE, $handler, $id, $serialization);
}

/** Remove the session files (40 letters and digits, nothing else) an earlier run left in a fixture directory. */
function clearSessionFiles(string $directory): void
{
    if (! is_dir($directory)) {
        mkdir($directory, 0777, true);

        return;
    }
    foreach (scandir($directory) as $name) {
        if (preg_match('/^[A-Za-z0-9]{40}$/', $name) && is_file("{$directory}/{$name}")) {
            unlink("{$directory}/{$name}");
        }
    }
}

/** A fresh temporary directory, so file sessions are read with a new modification time. */
function temporaryDirectory(): string
{
    $directory = sys_get_temp_dir().'/cognate-compat-'.bin2hex(random_bytes(8));
    mkdir($directory, 0700);

    return $directory;
}

// ---------------------------------------------------------------------------------------------
// generate: Laravel PHP produces
// ---------------------------------------------------------------------------------------------

function generate(string $out): void
{
    writeJson("{$out}/encryption.json", generateEncryption());
    writeJson("{$out}/cookies.json", generateCookies());
    writeJson("{$out}/hashing.json", generateHashing());
    writeJson("{$out}/sessions.json", generateSessions($out));
    writeJson("{$out}/session-ids.json", generateSessionIds());

    fwrite(STDOUT, 'wrote the illuminate/encryption '.producer()['version']." fixtures to {$out}\n");
}

function generateEncryption(): array
{
    $strings = [];
    foreach (CIPHERS as $cipher) {
        $pair = keyPair($cipher);
        $current = encrypter($cipher, $pair['current']);
        foreach (plaintexts() as $name => $plaintext) {
            $strings[] = [
                'name' => "{$cipher}/{$name}",
                'cipher' => $cipher,
                'key' => 'current',
                'plaintext' => $plaintext,
                'payload' => $current->encryptString($plaintext),
            ];
        }

        // A payload from before a key rotation: encrypted with what is now the previous key.
        $strings[] = [
            'name' => "{$cipher}/rotated",
            'cipher' => $cipher,
            'key' => 'previous',
            'plaintext' => 'encrypted before the key rotation',
            'payload' => encrypter($cipher, $pair['previous'])->encryptString('encrypted before the key rotation'),
        ];
    }

    $encrypter = appEncrypter();
    $object = ['user_id' => 42, 'roles' => ['admin', 'editor']];
    $values = [
        // Crypt::encrypt() serializes with PHP serialize() by default.
        ['name' => 'encrypt-array', 'cipher' => 'aes-256-cbc', 'format' => 'php-serialize', 'value' => $object, 'payload' => $encrypter->encrypt($object)],
        ['name' => 'encrypt-string', 'cipher' => 'aes-256-cbc', 'format' => 'php-serialize', 'value' => 'hello', 'payload' => $encrypter->encrypt('hello')],
        // The interoperable way: encode JSON yourself and encrypt the string.
        ['name' => 'encryptString-json', 'cipher' => 'aes-256-cbc', 'format' => 'json', 'value' => $object, 'payload' => $encrypter->encryptString(json_encode($object))],
    ];

    return ['producer' => producer(), 'strings' => $strings, 'values' => $values];
}

function generateCookies(): array
{
    $keys = keyPair('aes-256-cbc');
    $cookies = [];
    // Cookies from the current key, and from an app that still had the previous key as APP_KEY.
    foreach (['current' => encrypter('aes-256-cbc', $keys['current']), 'previous' => encrypter('aes-256-cbc', $keys['previous'])] as $key => $encrypter) {
        foreach (encryptCookies($encrypter, COOKIES) as $name => $setCookie) {
            $cookies[] = ['name' => $name, 'value' => COOKIES[$name], 'key' => $key, 'set_cookie' => $setCookie];
        }
    }

    return ['producer' => producer(), 'cookies' => $cookies];
}

function generateHashing(): array
{
    $hashes = [];
    foreach ([[12, 'bcrypt-12', PASSWORD], [12, 'bcrypt-12-unicode', UNICODE_PASSWORD], [10, 'bcrypt-10', PASSWORD]] as [$rounds, $name, $password]) {
        $hashes[] = ['name' => $name, 'algorithm' => 'bcrypt', 'rounds' => $rounds, 'password' => $password, 'hash' => (new BcryptHasher(['rounds' => $rounds]))->make($password)];
    }

    // bcrypt uses the first 72 bytes; Laravel PHP hashes longer passwords without complaint.
    $long = str_repeat('a', 100);
    $hashes[] = ['name' => 'bcrypt-10-long-password', 'algorithm' => 'bcrypt', 'rounds' => 10, 'password' => $long, 'hash' => (new BcryptHasher(['rounds' => 10]))->make($long)];

    if (defined('PASSWORD_ARGON2I')) {
        $hashes[] = ['name' => 'argon2i', 'algorithm' => 'argon2i', 'rounds' => null, 'password' => PASSWORD, 'hash' => (new ArgonHasher)->make(PASSWORD)];
    }
    if (defined('PASSWORD_ARGON2ID')) {
        $hashes[] = ['name' => 'argon2id', 'algorithm' => 'argon2id', 'rounds' => null, 'password' => PASSWORD, 'hash' => (new Argon2IdHasher)->make(PASSWORD)];
    }

    return ['producer' => producer(), 'hashes' => $hashes];
}

function generateSessions(string $out): array
{
    $sessions = [];
    foreach ([['php', 'php', false], ['json', 'json', false], ['json-encrypted', 'json', true]] as [$variant, $serialization, $encrypted]) {
        $directory = "sessions/{$variant}";
        clearSessionFiles("{$out}/{$directory}");

        $store = sessionStore("{$out}/{$directory}", $encrypted, $serialization);
        $store->start();
        $store->put('theme', 'dark');
        $store->put('cart', ['items' => [1, 2, 3]]);
        $store->flash('status', 'Saved!');
        $store->setPreviousUrl('https://example.test/dashboard');

        // A real login: SessionGuard stores the ID under login_web_<sha1> and regenerates the ID.
        $guard = sessionGuard($store);
        $guard->login(new GenericUser(['id' => USER_ID, 'password' => (new BcryptHasher(['rounds' => 4]))->make(PASSWORD), 'remember_token' => null]));
        $store->save();

        $cookies = encryptCookies(appEncrypter(), [SESSION_COOKIE => $store->getId()]);
        $sessions[] = [
            'variant' => $variant,
            'serialization' => $serialization,
            'encrypted' => $encrypted,
            'directory' => $directory,
            'id' => $store->getId(),
            'set_cookie' => $cookies[SESSION_COOKIE],
            'attributes' => $store->all(),
            'user_id' => USER_ID,
            'user_key' => $guard->getName(),
        ];
    }

    return ['producer' => producer(), 'sessions' => $sessions];
}

/**
 * The session ID a request's cookie names, when no live session has it: whether the request's
 * session keeps it. StartSession hands the cookie's ID to the store as `setId()` does here; the
 * store takes every ID of 40 letters and digits, whether or not a session has it, and makes a new
 * one for anything else.
 */
function generateSessionIds(): array
{
    $cases = [];
    foreach (['unknown' => str_repeat('unknown0', 5), 'expired' => str_repeat('expired1', 5), 'malformed' => 'no-session-id'] as $name => $id) {
        $directory = temporaryDirectory();
        try {
            if ($name === 'expired') {
                // Idle for three hours; the lifetime is two.
                $old = sessionStore($directory, false, 'json', $id);
                $old->start();
                $old->put('theme', 'dark');
                $old->save();
                touch("{$directory}/{$id}", time() - 3 * 3600);
                clearstatcache();
            }
            $store = sessionStore($directory, false, 'json');
            $store->setId($id);
            $store->start();
            $cases[] = [
                'name' => $name,
                'id' => $id,
                'set_cookie' => encryptCookies(appEncrypter(), [SESSION_COOKIE => $id])[SESSION_COOKIE],
                'kept' => $store->getId() === $id,
                'theme' => $store->get('theme'),
            ];
        } finally {
            clearSessionFiles($directory);
            rmdir($directory);
        }
    }

    return ['producer' => producer(), 'cases' => $cases];
}

// ---------------------------------------------------------------------------------------------
// verify: Laravel PHP consumes what Laravel Rust produced
// ---------------------------------------------------------------------------------------------

final class Checks
{
    private int $count = 0;

    private int $failed = 0;

    /**
     * Record one check. $expect is 'compatible' or 'incompatible' (a documented incompatibility that
     * the check pins, so a change in either framework shows up as a failure).
     */
    public function check(string $expect, string $name, callable $test): void
    {
        $this->count++;
        try {
            $result = $test();
            $passed = $result === true;
            $detail = is_string($result) ? $result : '';
        } catch (Throwable $error) {
            $passed = false;
            $detail = get_class($error).': '.$error->getMessage();
        }

        $label = $expect === 'compatible' ? 'compatible' : 'known incompatibility';
        fwrite(STDOUT, ($passed ? 'ok' : 'not ok')." {$this->count} - [{$label}] {$name}".($passed || $detail === '' ? '' : " ({$detail})")."\n");
        if (! $passed) {
            $this->failed++;
        }
    }

    public function finish(): int
    {
        fwrite(STDOUT, "1..{$this->count}\n# {$this->count} checks, {$this->failed} failed\n");

        return $this->failed === 0 ? 0 : 1;
    }
}

/** true, or a description of the mismatch. */
function same(mixed $expected, mixed $actual): bool|string
{
    return $expected === $actual ? true : 'expected '.json_encode($expected, JSON_UNESCAPED_UNICODE).', got '.json_encode($actual, JSON_UNESCAPED_UNICODE);
}

function verify(string $in): int
{
    $checks = new Checks;
    $producer = readJson("{$in}/encryption.json")['producer'];
    fwrite(STDOUT, "# Laravel PHP (illuminate/encryption ".producer()['version'].', PHP '.PHP_VERSION.") verifies {$producer['framework']} {$producer['version']} fixtures\n");

    verifyEncryption($checks, readJson("{$in}/encryption.json"));
    verifyCookies($checks, readJson("{$in}/cookies.json"));
    verifyHashing($checks, readJson("{$in}/hashing.json"));
    verifySessions($checks, readJson("{$in}/sessions.json"), $in);

    return $checks->finish();
}

function verifyEncryption(Checks $checks, array $fixtures): void
{
    foreach ($fixtures['strings'] as $case) {
        $checks->check('compatible', "encryption: decryptString() opens Rust {$case['name']} ({$case['key']} key)", static fn () => same(
            $case['plaintext'],
            appEncrypter($case['cipher'])->decryptString($case['payload']),
        ));
    }

    foreach ($fixtures['values'] as $case) {
        // Rust encrypt() writes JSON; Laravel PHP decrypt() unserialize()s and gets false.
        $checks->check('incompatible', "encryption: decrypt() can't read Rust encrypt() ({$case['name']}): JSON isn't PHP serialize()", static function () use ($case) {
            [$value, $warning] = quietly(static fn () => appEncrypter()->decrypt($case['payload']));

            return $value === false && $warning !== null && str_contains($warning, 'unserialize()')
                ? true
                : 'decrypt() returned '.var_export($value, true);
        });
        $checks->check('compatible', "encryption: json_decode(decryptString()) reads Rust encrypt() ({$case['name']})", static fn () => same(
            $case['value'],
            json_decode(appEncrypter()->decryptString($case['payload']), true, flags: JSON_THROW_ON_ERROR),
        ));
    }
}

function verifyCookies(Checks $checks, array $fixtures): void
{
    foreach ($fixtures['cookies'] as $cookie) {
        [$name, $value] = cookiePair($cookie['set_cookie']);
        $checks->check('compatible', "cookies: EncryptCookies decrypts Rust `{$cookie['name']}` ({$cookie['key']} key)", static fn () => same(
            $cookie['value'],
            decryptCookies(appEncrypter(), [$name => $value])[$name] ?? null,
        ));

        if ($cookie['key'] === 'current' && $cookie['name'] === 'theme') {
            $checks->check('compatible', 'cookies: a Rust value moved to another cookie name is rejected', static fn () => same(
                null,
                decryptCookies(appEncrypter(), ['locale' => $value])['locale'] ?? null,
            ));
        }
    }
}

function verifyHashing(Checks $checks, array $fixtures): void
{
    $hasher = new BcryptHasher(['rounds' => 12, 'verify' => true]);

    foreach ($fixtures['hashes'] as $case) {
        if (str_starts_with($case['hash'], '$2y$')) {
            $checks->check('compatible', "bcrypt: Hash::check() accepts Rust {$case['name']}", static fn () => $hasher->check($case['password'], $case['hash']));
            $checks->check('compatible', "bcrypt: Hash::needsRehash() at cost 12 on Rust {$case['name']} is ".($case['rounds'] === 12 ? 'false' : 'true'), static fn () => same(
                $case['rounds'] !== 12,
                $hasher->needsRehash($case['hash']),
            ));

            continue;
        }

        // Laravel Rust writes $2y$. Other Rust code (the bcrypt crate's default) writes $2b$, which
        // password_verify() accepts but Laravel's default `hashing.bcrypt.verify` check rejects.
        $checks->check('compatible', "bcrypt: password_verify() accepts {$case['name']}", static fn () => password_verify($case['password'], $case['hash']));
        $checks->check('incompatible', "bcrypt: Hash::check() with verify on throws for {$case['name']} (not \$2y\$)", static function () use ($hasher, $case) {
            try {
                $hasher->check($case['password'], $case['hash']);
            } catch (RuntimeException $error) {
                return same('This password does not use the Bcrypt algorithm.', $error->getMessage());
            }

            return 'Hash::check() did not throw';
        });
    }
}

function verifySessions(Checks $checks, array $fixtures, string $in): void
{
    foreach ($fixtures['sessions'] as $session) {
        $variant = $session['variant'];
        [$name, $value] = cookiePair($session['set_cookie']);
        $checks->check('compatible', "sessions ({$variant}): the Rust session cookie decrypts to the session ID", static fn () => same(
            $session['id'],
            decryptCookies(appEncrypter(), [$name => $value])[$name] ?? null,
        ));

        // Copy the file so the handler sees a fresh modification time and the fixture stays as it is.
        $directory = temporaryDirectory();
        copy("{$in}/{$session['directory']}/{$session['id']}", "{$directory}/{$session['id']}");

        try {
            if ($session['encrypted']) {
                $checks->check('incompatible', "sessions ({$variant}): EncryptedStore can't read a Rust SESSION_ENCRYPT payload (Laravel PHP encrypts serialize()d data)", static function () use ($directory, $session) {
                    $store = sessionStore($directory, true, 'json', $session['id']);
                    [, $warning] = quietly(static fn () => $store->start());

                    return $store->has('theme') ? 'the store read the data' : ($warning !== null && str_contains($warning, 'unserialize()') ? true : 'no unserialize() warning');
                });

                continue;
            }

            $checks->check('incompatible', "sessions ({$variant}): serialization 'php' (the default) can't read a Rust JSON payload", static function () use ($directory, $session) {
                $store = sessionStore($directory, false, 'php', $session['id']);
                $store->start();

                return same(['_token'], array_keys($store->all()));
            });

            $store = sessionStore($directory, false, 'json', $session['id']);
            $store->start();
            $checks->check('compatible', "sessions ({$variant}): serialization 'json' reads the Rust session data", static fn () => same(
                ['dark', ['items' => [1, 2, 3]], 'Saved!'],
                [$store->get('theme'), $store->get('cart'), $store->get('status')],
            ));
            $checks->check('compatible', "sessions ({$variant}): the CSRF token (_token) carries over", static fn () => same(
                $session['attributes']['_token'],
                $store->token(),
            ));
            // Laravel PHP's own layout after a request that flashed `status`: Store::ageFlashData().
            $checks->check('compatible', "sessions ({$variant}): flash bookkeeping (_flash.new/old) has Laravel PHP's layout", static fn () => same(
                ['new' => [], 'old' => ['status']],
                $store->get('_flash'),
            ));
            $checks->check('compatible', "sessions ({$variant}): the previous URL (_previous.url) carries over", static fn () => same(
                $session['attributes']['_previous']['url'],
                $store->previousUrl(),
            ));
            $checks->check('incompatible', "sessions ({$variant}): SessionGuard doesn't see the Rust user (`".RUST_USER_KEY."` vs `login_web_<sha1>`)", static function () use ($store, $session) {
                $guard = sessionGuard($store);

                return $guard->id() === null && $store->get(RUST_USER_KEY) === $session['user_id']
                    ? true
                    : 'guard id: '.var_export($guard->id(), true);
            });
        } finally {
            foreach (scandir($directory) as $file) {
                if (preg_match('/^[A-Za-z0-9]{40}$/', $file)) {
                    unlink("{$directory}/{$file}");
                }
            }
            rmdir($directory);
        }
    }
}

// ---------------------------------------------------------------------------------------------

// The command line runs only when this file is the entry script, so another script can include
// the harness and use its helpers.
if (realpath($argv[0] ?? '') !== __FILE__) {
    return;
}

$command = $argv[1] ?? null;
$dir = $argv[2] ?? null;

exit(match ($command) {
    'generate' => (static function () use ($dir): int {
        generate($dir ?? compatDir().'/fixtures/php');

        return 0;
    })(),
    'verify' => verify($dir ?? compatDir().'/fixtures/rust'),
    default => (static function (): int {
        fwrite(STDERR, "usage: php cognate-compat.php generate|verify [DIR]\n");

        return 2;
    })(),
});
