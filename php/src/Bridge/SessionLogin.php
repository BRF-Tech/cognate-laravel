<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Auth\EloquentUserProvider;
use Illuminate\Auth\Events\CurrentDeviceLogout;
use Illuminate\Auth\SessionGuard;
use Illuminate\Contracts\Auth\Factory as AuthFactory;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Container\Container;
use Illuminate\Contracts\Session\Middleware\AuthenticatesSessions;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Session\Middleware\AuthenticateSession;
use Illuminate\Session\Store;
use Throwable;

/**
 * Who the PHP session says is logged in, for `session/touch` asked with `user` (SessionToucher):
 * read from the session the touch has open, without the user's row, so no query runs here. The
 * caller reads that row anyway and finishes the check.
 *
 * The answer is `{"id", "ask", "password"}`:
 *
 * - `id`: the key SessionGuard keeps in the session, null when it holds none.
 * - `password`: null when the `web` group has no AuthenticateSession. Otherwise the password hash
 *   the session keeps (`{"hash", "mac"}`), which the caller compares with the user's as
 *   `AuthenticateSession::validatePasswordHash()` does: the HMAC-SHA256 of the user's password
 *   hash keyed with `app.key` as configured (`SessionGuard::hashPasswordForCookie()`; `mac`
 *   says this Laravel has it) or, the older form, the password hash itself.
 * - `ask`: the session alone doesn't decide, and the caller must ask `auth/user`: there is a
 *   remember-me cookie and no user in the session, the session keeps no password hash where
 *   AuthenticateSession wants one, or the guard, its provider, its model or the middleware is not
 *   Laravel's own. Never a guest by assumption: `id` null with `ask` false is a guest for PHP too.
 *
 * A caller whose row has another password asks once more, with `end` (`ends()`): PHP compares the
 * two itself and, when they still differ, ends the session as AuthenticateSession does. The answer
 * has `ended: true`, and the caller raises PHP's AuthenticationException on any page, a public one
 * too.
 *
 * AuthenticateSession is looked for in the `web` group only: a route that adds it by itself isn't
 * seen here.
 */
final class SessionLogin
{
    private const ASK = ['id' => null, 'ask' => true, 'password' => null];

    public function __construct(
        private readonly Container $app,
        private readonly Config $config,
    ) {
    }

    /**
     * The guard a touch may be asked about, or null when only `auth/user` can answer for it.
     */
    public function guard(mixed $name): ?SessionGuard
    {
        if (! is_string($name) || ! in_array($name, (array) $this->config->get('cognate-bridge.auth.guards', ['web']), true)) {
            throw BridgeException::forbidden('guard_not_allowed', 'This guard is not listed in cognate-bridge.auth.guards.');
        }
        $guard = $this->app->make(AuthFactory::class)->guard($name);

        return $guard instanceof SessionGuard && get_class($guard) === SessionGuard::class && self::plainProvider($guard) ? $guard : null;
    }

    /**
     * @param  array<string, string>  $cookies  as the browser sent them
     * @return array{id: int|string|null, ask: bool, password: array{hash: string, mac: bool}|null}
     */
    public function read(Store $store, string $name, ?SessionGuard $guard, array $cookies): array
    {
        if ($guard === null) {
            return self::ASK;
        }
        $id = $store->get($guard->getName());
        if ($id === null) {
            return isset($cookies[$guard->getRecallerName()]) ? self::ASK : ['id' => null, 'ask' => false, 'password' => null];
        }
        $checks = $this->checksPassword();
        if ((! is_int($id) && ! is_string($id)) || $checks === null) {
            return self::ASK;
        }
        if (! $checks) {
            return ['id' => $id, 'ask' => false, 'password' => null];
        }
        $default = $this->app->make(AuthFactory::class)->getDefaultDriver();
        $hash = $store->get('password_hash_'.$default);
        if ($default !== $name || ! is_string($hash) || $hash === '') {
            return self::ASK;
        }

        return ['id' => $id, 'ask' => false, 'password' => ['hash' => $hash, 'mac' => method_exists($guard, 'hashPasswordForCookie')]];
    }

    /**
     * `AuthenticateSession::logout()`, when the session's password hash isn't its user's any more:
     * the session loses everything and CurrentDeviceLogout fires. False, and nothing is changed,
     * when PHP would keep the login. The caller deletes the browser's remember-me cookie
     * (SessionToucher's `user.forget`).
     */
    public function ends(Store $store, string $name, ?SessionGuard $guard): bool
    {
        $id = $guard?->getName() === null ? null : $store->get($guard->getName());
        $default = $this->app->make(AuthFactory::class)->getDefaultDriver();
        $kept = $store->get('password_hash_'.$default);
        if ($guard === null || $id === null || $default !== $name || ! is_string($kept) || $this->checksPassword() !== true) {
            return false;
        }
        $user = $guard->getProvider()->retrieveById($id);
        $password = $user?->getAuthPassword();
        if (! is_string($password) || $password === '' || hash_equals($password, $kept)
            || (method_exists($guard, 'hashPasswordForCookie') && hash_equals($guard->hashPasswordForCookie($password), $kept))) {
            return false;
        }
        $store->flush();
        $guard->getDispatcher()?->dispatch(new CurrentDeviceLogout($name, $user));

        return true;
    }

    /**
     * Whether the `web` group runs AuthenticateSession; null when it runs another class in its place.
     */
    private function checksPassword(): ?bool
    {
        try {
            $router = $this->app->make('router');
            $aliases = $router->getMiddleware();
            $web = (array) ($router->getMiddlewareGroups()['web'] ?? []);
        } catch (Throwable) {
            return null;
        }
        $checks = false;
        foreach ($web as $entry) {
            if (! is_string($entry)) {
                return null;
            }
            $class = explode(':', $entry, 2)[0];
            $class = $aliases[$class] ?? $class;
            if (! is_string($class)) {
                return null;
            }
            if ($class === AuthenticateSession::class) {
                $checks = true;
            } elseif (is_a($class, AuthenticatesSessions::class, true) || is_a($class, AuthenticateSession::class, true)) {
                return null;
            }
        }

        return $checks;
    }

    /**
     * Laravel's own Eloquent provider, whose user is the row its key names, with the password in `password`.
     */
    private static function plainProvider(SessionGuard $guard): bool
    {
        $provider = $guard->getProvider();
        if (get_class($provider) !== EloquentUserProvider::class || $provider->getQueryCallback() !== null) {
            return false;
        }
        $model = $provider->createModel();

        return $model instanceof Model
            && $model->getAuthIdentifierName() === $model->getKeyName()
            && $model->getAuthPasswordName() === 'password';
    }
}
