<?php

/**
 * Cognate for Laravel (Go target): compatibility kit, Laravel PHP checks what Laravel Go produced.
 *
 *   php verify-go.php [DIR]    (default: ../fixtures/go; COGNATE_FIXTURES_DIR=<another checkout> optional)
 *
 * The fixtures come from `go run ./compat/cmd/generate` (Laravel Go v0.2.0). Every check runs
 * Laravel's own classes through Cognate's harness (compat/php/cognate-compat.php of the Cognate
 * checkout, which can be included): appEncrypter(), decryptCookies(), sessionStore(),
 * sessionGuard(), Checks, same(), its keys (Cognate's compat/keys.json, test-only keys) and its
 * autoloader (COGNATE_COMPAT_AUTOLOAD). This file only states Laravel Go's expectations: each
 * check is 'compatible' or a pinned 'incompatible', so a change in either framework fails it.
 */

declare(strict_types=1);

use Illuminate\Hashing\BcryptHasher;

$cognate = getenv('COGNATE_FIXTURES_DIR');
if (! is_string($cognate) || $cognate === '') {
    // This repository: compat/php/ is two levels below its root.
    $cognate = dirname(__DIR__, 2);
}
$harness = $cognate.'/compat/php/cognate-compat.php';
if (! is_file($harness)) {
    fwrite(STDERR, "{$cognate} has no compat/php/cognate-compat.php (COGNATE_FIXTURES_DIR can name another Cognate checkout)\n");
    exit(2);
}
// A harness that runs its command line on include would exit here with its usage text.
if (! str_contains((string) file_get_contents($harness), '__FILE__')) {
    fwrite(STDERR, "{$harness} can't be included: it needs Cognate's includable harness (the command line runs only for the entry script)\n");
    exit(2);
}

require $harness;

/** Where Laravel Go's session guard keeps the user ID, as a string, inside Laravel Go's `data`. */
const GO_USER_KEY = '_auth.web.id';

function goFixturesDir(): string
{
    return dirname(__DIR__).'/fixtures/go';
}

function goVerify(string $in): int
{
    $encryption = readJson("{$in}/encryption.json");
    $producer = $encryption['producer'];
    if (($producer['framework'] ?? null) !== 'laravel-go') {
        fwrite(STDERR, "{$in} holds {$producer['framework']} fixtures, not laravel-go\n");

        return 2;
    }

    $checks = new Checks;
    fwrite(STDOUT, '# Laravel PHP (illuminate/encryption '.producer()['version'].', PHP '.PHP_VERSION.") verifies {$producer['framework']} {$producer['version']} ({$producer['runtime']}) fixtures\n");

    goVerifyEncryption($checks, $encryption);
    goVerifyCookies($checks, readJson("{$in}/cookies.json"));
    goVerifyHashing($checks, readJson("{$in}/hashing.json"));
    goVerifySessions($checks, readJson("{$in}/sessions.json"), $in);

    return $checks->finish();
}

function goVerifyEncryption(Checks $checks, array $fixtures): void
{
    foreach ($fixtures['strings'] as $case) {
        $checks->check('compatible', "encryption: decryptString() opens Go {$case['name']} ({$case['key']} key)", static fn () => same(
            $case['plaintext'],
            appEncrypter($case['cipher'])->decryptString($case['payload']),
        ));
    }

    foreach ($fixtures['values'] as $case) {
        // Laravel Go's Encrypt() writes JSON (crypt/crypt.go:235-242); decrypt() unserialize()s it
        // and gets false with a warning.
        $checks->check('incompatible', "encryption: decrypt() can't read Go Encrypt() ({$case['name']}): JSON isn't PHP serialize()", static function () use ($case) {
            [$value, $warning] = quietly(static fn () => appEncrypter()->decrypt($case['payload']));

            return $value === false && $warning !== null && str_contains($warning, 'unserialize()')
                ? true
                : 'decrypt() returned '.var_export($value, true);
        });
        $checks->check('compatible', "encryption: json_decode(decryptString()) reads Go Encrypt() ({$case['name']})", static fn () => same(
            $case['value'],
            json_decode(appEncrypter()->decryptString($case['payload']), true, flags: JSON_THROW_ON_ERROR),
        ));
    }
}

function goVerifyCookies(Checks $checks, array $fixtures): void
{
    foreach ($fixtures['cookies'] as $cookie) {
        [$name, $value] = cookiePair($cookie['set_cookie']);
        $checks->check('compatible', "cookies: EncryptCookies decrypts Go `{$cookie['name']}` ({$cookie['key']} key)", static fn () => same(
            $cookie['value'],
            decryptCookies(appEncrypter(), [$name => $value])[$name] ?? null,
        ));

        if ($cookie['key'] === 'current' && $cookie['name'] === 'theme') {
            $checks->check('compatible', 'cookies: a Go value moved to another cookie name is rejected', static fn () => same(
                null,
                decryptCookies(appEncrypter(), ['locale' => $value])['locale'] ?? null,
            ));
        }
    }
}

function goVerifyHashing(Checks $checks, array $fixtures): void
{
    $hasher = new BcryptHasher(['rounds' => 12, 'verify' => true]);

    foreach ($fixtures['hashes'] as $case) {
        if (str_starts_with($case['hash'], '$2y$')) {
            $checks->check('compatible', "bcrypt: Hash::check() accepts Go {$case['name']}", static fn () => $hasher->check($case['password'], $case['hash']));
            $checks->check('compatible', "bcrypt: Hash::needsRehash() at cost 12 on Go {$case['name']} is ".($case['rounds'] === 12 ? 'false' : 'true'), static fn () => same(
                $case['rounds'] !== 12,
                $hasher->needsRehash($case['hash']),
            ));

            continue;
        }

        // hash.Make writes $2y$ (hash/hash.go:165-167). Other Go code, such as
        // golang.org/x/crypto/bcrypt, writes $2a$: password_verify() accepts it, Laravel's default
        // `hashing.bcrypt.verify` check rejects it.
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

function goVerifySessions(Checks $checks, array $fixtures, string $in): void
{
    foreach ($fixtures['sessions'] as $session) {
        $variant = $session['variant'];
        $attributes = $session['attributes'];
        [$name, $value] = cookiePair($session['set_cookie']);
        $checks->check('compatible', "sessions ({$variant}): the Go session cookie decrypts to the session ID", static fn () => same(
            $session['id'],
            decryptCookies(appEncrypter(), [$name => $value])[$name] ?? null,
        ));

        // Copy the file so the handler sees a fresh modification time and the fixture stays as it is.
        $directory = temporaryDirectory();
        copy("{$in}/{$session['directory']}/{$session['id']}", "{$directory}/{$session['id']}");

        try {
            if ($session['encrypted']) {
                // Laravel Go encrypts its JSON payload with encryptString (middleware/session.go:209-212).
                $checks->check('compatible', "sessions ({$variant}): decryptString() opens the Go SESSION_ENCRYPT payload (Laravel Go's JSON payload)", static fn () => same(
                    $attributes,
                    json_decode(appEncrypter()->decryptString((string) file_get_contents("{$directory}/{$session['id']}")), true, flags: JSON_THROW_ON_ERROR),
                ));
                $checks->check('incompatible', "sessions ({$variant}): EncryptedStore can't read a Go SESSION_ENCRYPT payload (Laravel PHP decrypt()s with unserialize())", static function () use ($directory, $session) {
                    $store = sessionStore($directory, true, 'json', $session['id']);
                    [, $warning] = quietly(static fn () => $store->start());

                    return array_keys($store->all()) !== ['_token']
                        ? 'the store read '.json_encode(array_keys($store->all()))
                        : ($warning !== null && str_contains($warning, 'unserialize()') ? true : 'no unserialize() warning');
                });

                continue;
            }

            $checks->check('incompatible', "sessions ({$variant}): serialization 'php' (the default) can't read a Go JSON payload", static function () use ($directory, $session) {
                $store = sessionStore($directory, false, 'php', $session['id']);
                $store->start();

                return same(['_token'], array_keys($store->all()));
            });

            // Laravel Go keeps {token, data, flash_new, flash_old, previous_url} (session/session.go:57-67):
            // PHP's json Store::start() reads that object as the attributes and adds a fresh _token.
            $store = sessionStore($directory, false, 'json', $session['id']);
            $store->start();
            $checks->check('incompatible', "sessions ({$variant}): serialization 'json' sees Laravel Go's payload keys as attributes, plus a fresh _token", static fn () => same(
                [...array_keys($attributes), '_token'],
                array_keys($store->all()),
            ));
            $checks->check('incompatible', "sessions ({$variant}): the Go session data isn't at the top level (it is under `data`)", static fn () => same(
                [null, null, null, 'dark'],
                [$store->get('theme'), $store->get('cart'), $store->get('status'), $store->get('data.theme')],
            ));
            $checks->check('incompatible', "sessions ({$variant}): the CSRF token doesn't carry over (Go's `token` isn't PHP's `_token`)", static fn () => $store->token() !== $attributes['token'] && $store->get('token') === $attributes['token']
                ? true
                : 'token: '.var_export($store->token(), true));
            $checks->check('incompatible', "sessions ({$variant}): flash bookkeeping (Go's flash_new/flash_old) isn't PHP's _flash", static fn () => same(
                [null, $attributes['flash_old']],
                [$store->get('_flash'), $store->get('flash_old')],
            ));
            $checks->check('incompatible', "sessions ({$variant}): the previous URL (Go's previous_url) isn't PHP's _previous.url", static fn () => same(
                [null, $attributes['previous_url']],
                [$store->previousUrl(), $store->get('previous_url')],
            ));
            $checks->check('incompatible', "sessions ({$variant}): SessionGuard doesn't see the Go user (`data.".GO_USER_KEY."` vs `login_web_<sha1>`)", static function () use ($store, $session) {
                $guard = sessionGuard($store);

                return $guard->id() === null && $store->get('data.'.GO_USER_KEY) === $session['user_id']
                    ? true
                    : 'guard id: '.var_export($guard->id(), true).', Go user: '.var_export($store->get('data.'.GO_USER_KEY), true);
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

exit(goVerify($argv[1] ?? goFixturesDir()));
