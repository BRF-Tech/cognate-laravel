<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Auth\EloquentUserProvider;
use Illuminate\Auth\Events\CurrentDeviceLogout;
use Illuminate\Auth\Events\Login;
use Illuminate\Auth\SessionGuard;
use Illuminate\Contracts\Auth\Authenticatable;
use Illuminate\Contracts\Auth\Factory as AuthFactory;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Container\Container;
use Illuminate\Contracts\Encryption\DecryptException;
use Illuminate\Contracts\Session\Middleware\AuthenticatesSessions;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Http\Request;
use Illuminate\Session\Middleware\AuthenticateSession;
use Illuminate\Session\NullSessionHandler;
use Illuminate\Session\Store;
use Illuminate\Support\Arr;
use Illuminate\Support\Facades\Date;
use Illuminate\Support\Str;
use Throwable;

/**
 * Who the PHP session says is logged in, for `session/touch` asked with `user` (SessionToucher):
 * read from the session the touch has open, without the user's row, so no query runs here but the one of
 * `keepHash()`. The caller reads that row anyway and finishes the check.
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
 *   AuthenticateSession wants one and `keepHash()` found none, or the guard, its provider, its model or the
 *   middleware is not Laravel's own. Never a guest by assumption: `id` null with `ask` false is a guest for PHP too.
 *
 * A caller whose row has another password asks once more, with `end` (`ends()`): PHP compares the
 * two itself and, when they still differ, ends the session as AuthenticateSession does. The answer
 * has `ended: true`, and the caller raises PHP's AuthenticationException on any page, a public one
 * too.
 *
 * With `login` the remember-me cookie is settled too, by Laravel's own guard: `id` is the user it logs in
 * (`remembered()`, `enter()`), or null with `ask` false when it logs nobody in.
 *
 * AuthenticateSession is looked for in the `web` group only: a route that adds it by itself isn't
 * seen here.
 */
final class SessionLogin
{
    private const KEPT = 'cognate-bridge session/write remembered';

    /** How long a request may take between its touch and its close. */
    private const KEPT_SECONDS = 300;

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
     * Keeps the user's password hash in a session that has a login and none yet, as AuthenticateSession does
     * on the first request after it (`storePasswordHashInSession()`): an older Laravel's login leaves it out.
     * Without it a later password change would not end this session. False, and nothing is changed, when
     * there is nothing to keep.
     */
    public function keepHash(Store $store, string $name, ?SessionGuard $guard): bool
    {
        if ($guard === null || $name !== $this->app->make(AuthFactory::class)->getDefaultDriver() || $store->get('password_hash_'.$name) !== null
            || (! is_int($id = $store->get($guard->getName())) && ! is_string($id)) || $this->checksPassword() !== true) {
            return false;
        }
        $password = (string) $guard->getProvider()->retrieveById($id)?->getAuthPassword();
        if (! $password) {
            return false;
        }
        $store->put('password_hash_'.$name, self::hashOf($guard, $password));

        return true;
    }

    private static function hashOf(SessionGuard $guard, string $password): string
    {
        return method_exists($guard, 'hashPasswordForCookie') ? $guard->hashPasswordForCookie($password) : $password;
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
     * The user the browser's remember-me cookie logs in to a session without one; null when the cookie logs
     * nobody in, and false when only `auth/user` can say. Laravel's own guard decides, on a session that is
     * thrown away: nothing is written and no event fires. Asked once for a request: what is answered and
     * what is saved are the same user.
     */
    public function remembered(Store $store, string $name, ?SessionGuard $guard, Request $visitor): Authenticatable|null|false
    {
        if ($guard === null || $store->get($guard->getName()) !== null || ! $visitor->cookies->has($guard->getRecallerName())
            || $name !== $this->app->make(AuthFactory::class)->getDefaultDriver() || $this->checksPassword() === null) {
            return false;
        }
        $user = SessionVisitor::guard($this->app, $guard, $name, new Store('none', new NullSessionHandler), $visitor)->user();
        $id = $user?->getAuthIdentifier();

        return $id === null || is_int($id) || is_string($id) ? $user : false;
    }

    /**
     * Whether AuthenticateSession refuses the cookie that logs `remembered()`'s user in: it was made with
     * another password. Laravel's guard sees that itself from 12.69.0 and 13.30.1 on; before those it logs
     * the user in, and only the middleware ends the session (`AuthenticateSession::handle()`, `viaRemember()`).
     */
    public function refuses(SessionGuard $guard, Authenticatable $user, Request $visitor): bool
    {
        $password = (string) $user->getAuthPassword();
        if (! $password || $this->checksPassword() !== true) {
            return false;
        }
        $hash = explode('|', (string) $visitor->cookies->get($guard->getRecallerName()))[2] ?? '';

        return ! $hash || ! self::isHashOf($guard, $password, $hash);
    }

    /**
     * The password hash that makes AuthenticateSession end the session of a user Laravel logs in from the
     * cookie: the one the session still keeps from another login, or an empty one, which is nobody's, for a
     * cookie it `refuses()`. The caller finds that it isn't the user's and asks for the end with `end`.
     *
     * @return array{hash: string, mac: bool}|null
     */
    public function outdated(Store $store, string $name, SessionGuard $guard, Authenticatable $user, Request $visitor): ?array
    {
        $password = (string) $user->getAuthPassword();
        if (! $password || $this->checksPassword() !== true) {
            return null;
        }
        $kept = $this->refuses($guard, $user, $visitor) ? '' : $store->get('password_hash_'.$name);
        if ($kept === null || (is_string($kept) && self::isHashOf($guard, $password, $kept))) {
            return null;
        }

        return ['hash' => is_string($kept) ? $kept : '', 'mac' => method_exists($guard, 'hashPasswordForCookie')];
    }

    private static function isHashOf(SessionGuard $guard, string $password, string $kept): bool
    {
        return hash_equals($password, $kept)
            || (method_exists($guard, 'hashPasswordForCookie') && hash_equals($guard->hashPasswordForCookie($password), $kept));
    }

    /**
     * Logs `remembered()`'s user in, as the first `auth()->user()` of a request does
     * (`SessionGuard::updateSession()`, `fireLoginEvent()`): the session gets the user, another ID and
     * another token, the old one is gone, and Login fires. Laravel's guard keeps the password hash of a user
     * who has one in a session without any (`loginKeepsHash()`), and AuthenticateSession, where the `web`
     * group has it, does so afterwards. `$token` is the one `keep()` told.
     */
    public function enter(Store $store, string $name, SessionGuard $guard, Authenticatable $user, ?string $token = null): void
    {
        $store->put($guard->getName(), $user->getAuthIdentifier());
        $store->regenerate(true);
        $password = (string) $user->getAuthPassword();
        if ($password && ! $store->has('password_hash_'.$name) && self::loginKeepsHash($this->app->make('app')->version())) {
            $store->put('password_hash_'.$name, self::hashOf($guard, $password));
        }
        $guard->getDispatcher()?->dispatch(new Login($name, $user, true));
        if ($token !== null) {
            $store->put('_token', $token);
        }
        if ($password && $this->checksPassword() === true) {
            $store->put('password_hash_'.$name, self::hashOf($guard, $password));
        }
    }

    /**
     * Whether this Laravel's guard keeps the password hash when a remember-me cookie logs its user in:
     * 13.50.0 and later, and 12.79.0 and later of Laravel 12. It is the Laravel that runs here, not the one
     * the facts were collected with: PHP writes this session.
     */
    public static function loginKeepsHash(string $laravel): bool
    {
        return version_compare($laravel, '13.50.0', '>=')
            || (version_compare($laravel, '12.79.0', '>=') && version_compare($laravel, '13.0.0-dev', '<'));
    }

    /**
     * What a held session of a remembered visitor leaves with the caller until the close: the token the
     * session gets with the login, which the page may print before that, and `kept`, the same token and the
     * session as it is now. Laravel keeps the session in memory meanwhile, so another request that logs the
     * visitor in and moves the session takes nothing from this one. Only PHP reads `kept` (`app.key`).
     *
     * No login is in it: not another guard's, no password hash and no confirmed password, which a logout in
     * between would otherwise not end. A session that would fill more than half of a bridge request
     * (`cognate-bridge.max_body`) stays out, and `restore()` says so when it is needed. It is good for one
     * request: `kept()` refuses it after KEPT_SECONDS.
     *
     * @return array{next_token: string, kept: string}
     */
    public function keep(Store $store, string $name, SessionGuard $guard, Request $visitor): array
    {
        $token = Str::random(40);
        $data = array_filter($store->all(), static fn ($key) => preg_match('/^(login_.+_[0-9a-f]{40}|password_hash_.+)$/', (string) $key) !== 1, ARRAY_FILTER_USE_KEY);
        Arr::forget($data, 'auth.password_confirmed_at');
        $seal = fn (?array $data): string => $this->app->make('encrypter')->encrypt([
            'for' => self::KEPT,
            'until' => Date::now()->getTimestamp() + self::KEPT_SECONDS,
            'guard' => $name,
            'id' => $store->getId(),
            'cookie' => self::digest($guard, $visitor),
            'token' => $token,
            'held' => $store->token(),
            'data' => $data,
        ]);
        $kept = $seal($data);

        return ['next_token' => $token, 'kept' => strlen($kept) * 2 > (int) $this->config->get('cognate-bridge.max_body', 1048576) ? $seal(null) : $kept];
    }

    /**
     * Puts what `keep()` left in place of a session the store no longer has, or has under this ID with
     * another token: another request logged the visitor in and moved the session, and a third one, with the
     * old cookie, may have started an empty one there since. Only where the cookie still logs its user in: after a logout, which makes it
     * worthless, nothing comes back.
     *
     * @param  array{guard: string, token: string, held: string, data: array<string, mixed>|null}  $kept
     */
    public function restore(Store $store, array $kept): void
    {
        if ($kept['data'] === null) {
            throw new BridgeException(409, 'session_moved', 'Another request moved the session, and it was too large for the touch to keep (cognate-bridge.max_body).');
        }
        $store->flush();
        $store->replace($kept['data']);
    }

    /**
     * What `keep()` left, for the session and the cookie it was made for and no other.
     *
     * @return array{guard: string, token: string, held: string, data: array<string, mixed>|null}
     */
    public function kept(string $kept, ?string $id, Request $visitor): array
    {
        try {
            $left = $this->app->make('encrypter')->decrypt($kept);
        } catch (DecryptException) {
            $left = null;
        }
        if (! is_array($left) || ($left['for'] ?? null) !== self::KEPT || $id === null || $left['id'] !== $id
            || ($guard = $this->guard($left['guard'])) === null || ! hash_equals($left['cookie'], self::digest($guard, $visitor))) {
            throw BridgeException::badRequest('`kept` is not what the touch answered for this session and its remember-me cookie.');
        }
        if ($left['until'] < Date::now()->getTimestamp()) {
            throw new BridgeException(409, 'kept_expired', 'The request took longer than '.self::KEPT_SECONDS.' seconds, and what the touch kept of the session is no longer good.');
        }

        return $left;
    }

    private static function digest(SessionGuard $guard, Request $visitor): string
    {
        return hash('sha256', (string) $visitor->cookies->get($guard->getRecallerName()));
    }

    /**
     * `AuthenticateSession::logout()`, when the session's password hash isn't its user's any more:
     * the session loses everything and CurrentDeviceLogout fires. False, and nothing is changed,
     * when PHP would keep the login. The caller deletes the browser's remember-me cookie
     * (SessionToucher's `user.forget`). A session without a login that keeps another login's hash ends the
     * same way when the cookie logs its user in, under another ID.
     *
     * The caller asks after it saw a login with another password. A session without one by now was ended by
     * another request in between: PHP still has the copy it read, and ends that one too. What the other
     * request left stays. A cookie AuthenticateSession `refuses()` ends the session like an outdated hash.
     */
    public function ends(Store $store, string $name, ?SessionGuard $guard, Request $visitor): bool
    {
        $user = $this->remembered($store, $name, $guard, $visitor);
        if ($guard !== null && $user instanceof Authenticatable) {
            if ($this->outdated($store, $name, $guard, $user, $visitor) === null) {
                return false;
            }
            $store->migrate(true);
            $guard->getDispatcher()?->dispatch(new Login($name, $user, true));
            $guard->getDispatcher()?->dispatch(new CurrentDeviceLogout($name, $user));
            $store->flush();

            return true;
        }
        $default = $this->app->make(AuthFactory::class)->getDefaultDriver();
        if ($guard === null || $default !== $name || $this->checksPassword() !== true) {
            return false;
        }
        $id = $store->get($guard->getName());
        if ($id === null) {
            return true;
        }
        $kept = $store->get('password_hash_'.$default);
        if (! is_string($kept)) {
            return false;
        }
        $user = $guard->getProvider()->retrieveById($id);
        $password = $user?->getAuthPassword();
        if (! is_string($password) || $password === '' || self::isHashOf($guard, $password, $kept)) {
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
