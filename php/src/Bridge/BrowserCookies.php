<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Contracts\Container\Container;
use Illuminate\Cookie\Middleware\EncryptCookies;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

/**
 * The browser's cookies a bridge call carries (`{"cookies": {name: value}}`), as the PHP app's
 * own middleware reads them.
 *
 * Cookies may arrive encrypted (straight from the browser) or already decrypted (a Laravel Rust
 * route in the `web` group, whose EncryptCookies rewrites the Cookie header, when both apps share
 * APP_KEY). A value that is already a session ID, a cookie-driver payload or a recaller is used as
 * it is; anything else goes through the app's own EncryptCookies middleware. Accepting a plain
 * session ID is safe here because only a caller holding the bridge key gets this far.
 */
final class BrowserCookies
{
    /**
     * The `cookies` object of a call's input: names and values, both text.
     *
     * @param  array<string, mixed>  $input
     * @return array<string, string>
     */
    public static function fromInput(array $input): array
    {
        $cookies = $input['cookies'] ?? [];
        if (! is_array($cookies) || ($cookies !== [] && array_is_list($cookies))) {
            throw BridgeException::badRequest('`cookies` must be an object of cookie names and values.');
        }

        return array_filter($cookies, static fn ($value, $name) => is_string($value) && is_string($name), ARRAY_FILTER_USE_BOTH);
    }

    /**
     * @param  array<string, string>  $cookies
     * @return array<string, string|null>
     */
    public static function decrypt(Container $app, array $cookies): array
    {
        $plain = [];
        $encrypted = [];
        foreach ($cookies as $name => $value) {
            // Already decrypted: a session ID, a cookie-driver payload, or a recaller
            // (`id|token|hash`; an encrypted value is base64 and never holds `|`).
            if ((ctype_alnum($value) && strlen($value) === 40) || str_starts_with($value, '{') || str_contains($value, '|')) {
                $plain[$name] = $value;
            } else {
                $encrypted[$name] = $value;
            }
        }
        if ($encrypted === []) {
            return $plain;
        }

        $decrypted = [];
        $request = Request::create('/', 'GET', [], $encrypted);
        /** @var EncryptCookies $middleware */
        $middleware = $app->make(EncryptCookies::class);
        $middleware->handle($request, static function (Request $request) use (&$decrypted): Response {
            $decrypted = $request->cookies->all();

            return new Response;
        });

        return array_merge($decrypted, $plain);
    }
}
