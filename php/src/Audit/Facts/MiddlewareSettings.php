<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

use Closure;
use ReflectionClass;
use ReflectionException;
use ReflectionFunction;
use ReflectionFunctionAbstract;
use ReflectionProperty;

/**
 * How the booted app configures Laravel's own HTTP middleware (http-middleware.php's `settings`):
 * the static properties `withMiddleware()` and the middleware's own setters fill, and the
 * configuration two of them read.
 *
 * A setting this Laravel doesn't have yet is written as that Laravel behaves: `HandleCors::skipWhen()`
 * is new in 12.48. One that is there and can't be read is left out, never written as the default:
 * the generator answers 501 where it doesn't know a setting.
 */
final class MiddlewareSettings
{
    /** A property that isn't there. */
    public const UNKNOWN = "\0unknown";

    private const TRUST_PROXIES = 'Illuminate\Http\Middleware\TrustProxies';

    private const HANDLE_CORS = 'Illuminate\Http\Middleware\HandleCors';

    private const TRIM = 'Illuminate\Foundation\Http\Middleware\TrimStrings';

    private const EMPTY_TO_NULL = 'Illuminate\Foundation\Http\Middleware\ConvertEmptyStringsToNull';

    private const COOKIES = 'Illuminate\Cookie\Middleware\EncryptCookies';

    private const SIGNATURE = 'Illuminate\Routing\Middleware\ValidateSignature';

    private const GUESTS = 'Illuminate\Auth\Middleware\Authenticate';

    private const USERS = 'Illuminate\Auth\Middleware\RedirectIfAuthenticated';

    private const LIVEWIRE = 'Livewire\Mechanisms\HandleRequests\HandleRequests';

    private const DOWN = 'Illuminate\Foundation\Http\Middleware\PreventRequestsDuringMaintenance';

    /** The application skeleton's own one, up to Laravel 10. */
    private const APP_DOWN = 'App\Http\Middleware\PreventRequestsDuringMaintenance';

    /**
     * @param  object  $config  the config repository (`get(string $key): mixed`)
     * @return array<string, mixed>
     */
    public static function read(object $config): array
    {
        $clear = self::property(self::COOKIES, 'neverEncrypt', 'except', []);

        return self::known([
            'cors' => self::known([
                'config' => $config->get('cors'),
                'skip' => self::count(self::property(self::HANDLE_CORS, 'skipCallbacks', 'skipWhen', [])),
            ]),
            'proxies' => self::known([
                'at' => self::property(self::TRUST_PROXIES, 'alwaysTrustProxies', 'at'),
                'headers' => self::property(self::TRUST_PROXIES, 'alwaysTrustHeaders', 'withHeaders'),
                'config' => $config->get('trustedproxy.proxies'),
            ]),
            'trim' => self::known([
                'except' => self::property(self::TRIM, 'neverTrim', 'except', []),
                'skip' => self::count(self::property(self::TRIM, 'skipCallbacks', 'skipWhen', [])),
            ]),
            'empty_to_null' => self::known([
                'skip' => self::count(self::property(self::EMPTY_TO_NULL, 'skipCallbacks', 'skipWhen', [])),
            ]),
            'cookies' => self::known([
                // Of the cookies the app may leave in clear, the two the generated app writes.
                'clear' => is_array($clear) ? array_values(array_intersect([$config->get('session.cookie'), 'XSRF-TOKEN'], $clear)) : $clear,
                'serialize' => self::property(self::COOKIES, 'serialize'),
                'session' => $config->get('session.cookie'),
            ]),
            'signature' => self::known([
                'except' => self::property(self::SIGNATURE, 'neverValidate', 'except', []),
            ]),
            'down' => self::known(['except' => self::openWhenDown(is_a(self::APP_DOWN, self::DOWN, true) ? self::APP_DOWN : self::DOWN)]),
            'guests' => self::redirect(self::property(self::GUESTS, 'redirectToCallback', 'redirectUsing')),
            'users' => self::redirect(self::property(self::USERS, 'redirectToCallback', 'redirectUsing')),
        ]);
    }

    /**
     * The value of a class's static property. Where the class has neither it nor the method that
     * fills it, this Laravel has no such setting: `$without` is how it behaves. Otherwise UNKNOWN.
     */
    public static function property(string $class, string $name, ?string $setter = null, mixed $without = null): mixed
    {
        try {
            return (new ReflectionProperty($class, $name))->getValue();
        } catch (ReflectionException) {
            return $setter !== null && class_exists($class) && ! method_exists($class, $setter) ? $without : self::UNKNOWN;
        }
    }

    /**
     * The paths the middleware of `php artisan down` leaves open: its `$except`, and what
     * `PreventRequestsDuringMaintenance::except()` was given (Laravel gives it the health route). UNKNOWN
     * where the class decides otherwise.
     */
    public static function openWhenDown(string $class): mixed
    {
        try {
            $middleware = new ReflectionClass($class);
            foreach (['handle', 'inExceptArray', 'getExcludedPaths'] as $method) {
                if ($middleware->hasMethod($method) && str_starts_with($middleware->getMethod($method)->getDeclaringClass()->getName(), 'App\\')) {
                    return self::UNKNOWN;
                }
            }
            $own = $middleware->getDefaultProperties()['except'] ?? null;
            $given = $middleware->hasProperty('neverPrevent') ? $middleware->getStaticPropertyValue('neverPrevent') : [];
        } catch (ReflectionException) {
            return self::UNKNOWN;
        }
        $paths = is_array($own) && is_array($given) ? array_values(array_unique([...$own, ...$given])) : [null];

        return array_filter($paths, 'is_string') === $paths ? $paths : self::UNKNOWN;
    }

    /**
     * `default` for Laravel's own redirect, `app` for one the app gave. Laravel fills the guests'
     * one itself, with a closure of ApplicationBuilder::withMiddleware() that gives
     * `route('login')`; `redirectGuestsTo('/enter')` is a closure of Laravel's as well, of another
     * file.
     */
    public static function redirect(mixed $callback): string
    {
        if ($callback === null || $callback === self::UNKNOWN) {
            return $callback ?? 'default';
        }
        $file = $callback instanceof Closure ? (string) (new ReflectionFunction($callback))->getFileName() : '';

        return str_ends_with(strtr($file, '\\', '/'), '/Illuminate/Foundation/Configuration/ApplicationBuilder.php') ? 'default' : 'app';
    }

    /**
     * @param  array<string, mixed>  $values
     * @return array<string, mixed>
     */
    public static function known(array $values): array
    {
        return array_filter($values, static fn (mixed $value): bool => $value !== self::UNKNOWN);
    }

    /** How many `skipWhen()` callbacks there are besides Livewire's (isLivewires()). */
    private static function count(mixed $callbacks): mixed
    {
        return is_array($callbacks) ? count(array_filter($callbacks, static fn (mixed $callback): bool => ! self::isLivewires($callback))) : self::UNKNOWN;
    }

    /**
     * Livewire gives TrimStrings and ConvertEmptyStringsToNull a callback each, which skips a
     * request with an `X-Livewire` header. Its script sends that header to Livewire's own endpoint
     * only, and that route is PHP's. The callback is known by its code, read in 3.0.0, 3.6.4, 4.0.0
     * and the main branch (src/Mechanisms/HandleRequests/HandleRequests.php): one that decides
     * something else counts as the app's.
     */
    private static function isLivewires(mixed $callback): bool
    {
        if (! $callback instanceof Closure) {
            return false;
        }
        $closure = new ReflectionFunction($callback);
        $class = $closure->getClosureScopeClass();

        return $class?->getName() === self::LIVEWIRE
            && $class->hasMethod('isLivewireRequest')
            && str_ends_with(self::code($closure), '::skipWhen(function () { return $this->isLivewireRequest(); });')
            && preg_replace('/^public /', '', self::code($class->getMethod('isLivewireRequest'))) === "function isLivewireRequest() { return request()->hasHeader('X-Livewire'); }";
    }

    /** The lines a function is written on, with one space between the words. */
    private static function code(ReflectionFunctionAbstract $function): string
    {
        $lines = $function->getFileName() === false ? [] : (file($function->getFileName()) ?: []);
        $start = (int) $function->getStartLine();

        return trim((string) preg_replace('/\s+/', ' ', implode('', array_slice($lines, $start - 1, (int) $function->getEndLine() - $start + 1))));
    }
}
