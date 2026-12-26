<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Auth\Recaller;
use Illuminate\Auth\SessionGuard;
use Illuminate\Contracts\Auth\Authenticatable;
use Illuminate\Contracts\Auth\Factory as AuthFactory;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Container\Container;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Http\Request;
use Illuminate\Session\CookieSessionHandler;
use Illuminate\Session\SessionManager;
use Illuminate\Session\Store;
use Throwable;

/**
 * `POST /_cognate-bridge/auth/user`: who is logged in to the PHP app, for the cookies a browser sent to
 * the Rust app.
 *
 * PHP reads its own session, so every session driver works, `SESSION_ENCRYPT` included, with
 * either serialization. The session is only read: nothing is written back, no flash data ages,
 * no garbage collection runs, and the shared session store and guard are left untouched (the
 * resolver works on a copy of the store and asks the guard's user provider directly).
 *
 * Cookies may arrive encrypted (straight from the browser) or already decrypted (a Laravel Rust
 * route in the `web` group, whose EncryptCookies rewrites the Cookie header, when both apps share
 * APP_KEY). A value that is already a session ID, or a cookie-driver payload, is used as it is;
 * anything else goes through the app's own EncryptCookies middleware. Accepting a plain session
 * ID is safe here because only a caller holding the bridge key gets this far.
 *
 * Without a user in the session, the guard's remember-me cookie is read: its token is checked
 * against the user provider and its password hash against the user's, as SessionGuard does, but
 * the user isn't logged in (that would write a session and cycle the token). The answer says
 * which one it was (`via`: `session` or `remember`). A session whose password hash no longer
 * matches (AuthenticateSession) counts as a guest.
 *
 * A differential-test replay (`cargo cognate diff`) may name the user its recorded test acted as on
 * this guard (`"replay": {"act_as": "<guard>:<id>", "token"}`, in the signed body): answered
 * only in a replay copy (the replay shim `Cognate\Diff\ActAs` is bound) and only with that copy's
 * token, else `403 replay_not_allowed`, logged. Anywhere else the field can't do anything.
 */
final class AuthUserResolver
{
    public function __construct(
        private readonly Container $app,
        private readonly Config $config,
    ) {
    }

    /**
     * @param  array<string, mixed>  $input  `{"cookies": {name: value}, "guard"?: name}`
     * @return array{type: string, id: int|string, attributes: array<string, mixed>|object}|null
     */
    public function resolve(array $input): ?array
    {
        $cookies = BrowserCookies::fromInput($input);

        $guards = (array) $this->config->get('cognate-bridge.auth.guards', ['web']);
        $guardName = $input['guard'] ?? ($guards[0] ?? 'web');
        if (! is_string($guardName) || ! in_array($guardName, $guards, true)) {
            throw BridgeException::forbidden('guard_not_allowed', 'This guard is not listed in cognate-bridge.auth.guards.');
        }

        /** @var AuthFactory $auth */
        $auth = $this->app->make(AuthFactory::class);
        $guard = $auth->guard($guardName);
        if (! $guard instanceof SessionGuard) {
            throw new BridgeException(500, 'bridge_misconfigured', "The guard `{$guardName}` is not a session guard.");
        }

        if (array_key_exists('replay', $input)) {
            return $this->replayed($input['replay'], $guardName, $guard);
        }

        $sessionCookie = (string) $this->config->get('session.cookie');
        $recallerCookie = $guard->getRecallerName();
        if (! isset($cookies[$sessionCookie]) && ! isset($cookies[$recallerCookie])) {
            return null;
        }
        $cookies = BrowserCookies::decrypt($this->app, $cookies);

        // The session first, as SessionGuard::user() does.
        $id = $cookies[$sessionCookie] ?? null;
        if (is_string($id) && ctype_alnum($id) && strlen($id) === 40) {
            $store = $this->readSession($id, $cookies);
            $userId = $store->get($guard->getName());
            if ($userId !== null) {
                $user = $guard->getProvider()->retrieveById($userId);
                if ($user !== null) {
                    // A session from before a password change is a guest (AuthenticateSession
                    // would log it out), whatever the remember cookie says.
                    return $this->passwordStillMatches($store, $guard, $auth, $user) ? $this->describe($user, 'session') : null;
                }
            }
        }

        // Then the remember-me cookie, read like SessionGuard::userFromRecaller() but without
        // logging the user in: no session is written, no Login event fires, the token isn't
        // cycled. The PHP app logs the user in from it on their next PHP page, as before.
        $recaller = $cookies[$recallerCookie] ?? null;
        if (! is_string($recaller)) {
            return null;
        }
        $user = $this->userFromRecaller(new Recaller($recaller), $guard);

        return $user === null ? null : $this->describe($user, 'remember');
    }

    private function userFromRecaller(Recaller $recaller, SessionGuard $guard): ?Authenticatable
    {
        if (! $recaller->valid()) {
            return null;
        }
        $user = $guard->getProvider()->retrieveByToken($recaller->id(), $recaller->token());
        if ($user === null) {
            return null;
        }
        $password = $user->getAuthPassword();
        if (! is_string($password)) {
            return null;
        }
        $hash = $recaller->hash();
        try {
            if (hash_equals($guard->hashPasswordForCookie($password), $hash)) {
                return $user;
            }
        } catch (Throwable) {
        }

        return hash_equals($password, $hash) ? $user : null;
    }

    /**
     * A replay's act-as on `$guardName`: the user the recorded test acted as, loaded by the
     * guard's provider, as the replay shim's `actAs()` loads it.
     *
     * @return array{type: string, id: int|string, attributes: array<string, mixed>|object, via: string}
     */
    private function replayed(mixed $replay, string $guardName, SessionGuard $guard): array
    {
        $shim = \Cognate\Diff\ActAs::class;
        if (! is_array($replay) || ! is_string($replay['act_as'] ?? null) || ! is_string($replay['token'] ?? null)) {
            throw BridgeException::badRequest('`replay` must hold `act_as` and `token` as text.');
        }
        if (! class_exists($shim) || ! $this->app->bound($shim) || ! $this->app->make($shim)->acceptsToken($replay['token'])) {
            self::warn('cognate bridge: auth/user refused a replay act-as outside a replay copy, or with the wrong token');

            throw BridgeException::forbidden('replay_not_allowed', 'Only a differential-test replay copy answers a replay, with its own token.');
        }
        $parsed = \Cognate\Diff\ReplayGuard::parseActAs($replay['act_as']);
        if ($parsed === null || $parsed[0] !== $guardName) {
            throw BridgeException::badRequest('`replay.act_as` must be <guard>:<id> on the guard asked about.');
        }
        $id = $parsed[1];
        $user = $guard->getProvider()->retrieveById(ctype_digit($id) ? (int) $id : $id);
        if ($user === null) {
            throw BridgeException::forbidden('replay_not_allowed', 'The act-as user is not in the database.');
        }

        return $this->describe($user, 'replay');
    }

    private static function warn(string $message): void
    {
        try {
            \Illuminate\Container\Container::getInstance()->make('log')->warning($message);
        } catch (Throwable) {
        }
    }

    /**
     * @param  array<string, string|null>  $cookies
     */
    private function readSession(string $id, array $cookies): Store
    {
        /** @var SessionManager $manager */
        $manager = $this->app->make('session');
        $store = clone $manager->driver();
        $store->flush();
        $store->setId($id);

        $handler = $store->getHandler();
        if ($handler instanceof CookieSessionHandler) {
            $handler->setRequest(Request::create('/', 'GET', [], array_filter($cookies, 'is_string')));
        }

        $store->start();

        return $store;
    }

    private function passwordStillMatches(Store $store, SessionGuard $guard, AuthFactory $auth, Authenticatable $user): bool
    {
        $key = 'password_hash_'.$auth->getDefaultDriver();
        if (! $store->has($key)) {
            return true;
        }
        $stored = $store->get($key);
        $hash = $user->getAuthPassword();
        if (! $hash) {
            // AuthenticateSession leaves a user without a password alone.
            return true;
        }
        if (! is_string($stored) || ! is_string($hash)) {
            return false;
        }
        try {
            if (hash_equals($guard->hashPasswordForCookie($hash), $stored)) {
                return true;
            }
        } catch (Throwable) {
        }

        return hash_equals($hash, $stored);
    }

    /**
     * @return array{type: string, id: int|string, attributes: array<string, mixed>|object, via: string}
     */
    private function describe(Authenticatable $user, string $via): array
    {
        $attributes = self::attributesOf($user, (array) $this->config->get('cognate-bridge.auth.attributes', ['name', 'email']));

        return [
            'type' => $user instanceof Model ? $user->getMorphClass() : 'user',
            'id' => $user->getAuthIdentifier(),
            'attributes' => $attributes === [] ? new \stdClass : $attributes,
            'via' => $via,
        ];
    }

    /**
     * The attributes of `$user` that may leave PHP: the listed ones
     * (`cognate-bridge.auth.attributes`), never `$hidden` ones. A package host's call carries them
     * with `acting_as` too (PeerClient).
     *
     * @param  array<array-key, mixed>  $allowed
     * @return array<string, mixed>
     */
    public static function attributesOf(Authenticatable $user, array $allowed): array
    {
        if (! $user instanceof Model) {
            return [];
        }
        $allowed = array_values(array_filter($allowed, 'is_string'));

        // attributesToArray applies casts and leaves out $hidden attributes (password,
        // remember_token): those never cross, even when listed.
        return array_intersect_key($user->attributesToArray(), array_flip($allowed));
    }
}
