<?php

declare(strict_types=1);

namespace Cognate\Bridge\Auth;

use Closure;
use Illuminate\Contracts\Auth\Authenticatable;
use Illuminate\Contracts\Auth\Factory as AuthFactory;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Container\Container;
use Cognate\Bridge\BridgeException;

/**
 * `acting_as`: a call (or a queued call) that names a user runs with that user set on the guard,
 * for the call only. `Auth::setUser` makes `auth()->user()`, `Gate`, policies and
 * `$request->user()`-free code see the user; nothing is written to a session, no Login event
 * fires, and the guard is put back afterwards, so a worker's next request starts as a guest.
 *
 * The user is named in the call's signed body (`"acting_as": {"guard": "web", "id": 7}`), never
 * in a header: only a caller holding the bridge key can choose it, and the Rust side takes it
 * from PhpUser, which the PHP app resolved from the browser's own session. A call without
 * `acting_as` runs as a guest; nothing ever defaults to a user.
 */
final class ActingAs
{
    public function __construct(
        private readonly Container $app,
        private readonly Config $config,
    ) {
    }

    /**
     * Checks the shape of a call's `acting_as`: `{"guard"?: name, "id": int|string}`.
     *
     * @return array{guard: string, id: int|string}|null
     */
    public function parse(mixed $value): ?array
    {
        if ($value === null) {
            return null;
        }
        if (! is_array($value) || ($value !== [] && array_is_list($value))) {
            throw new BridgeException(422, 'invalid_acting_as', '`acting_as` must be an object with an `id` and an optional `guard`.');
        }
        foreach (array_keys($value) as $key) {
            if (! in_array($key, ['guard', 'id'], true)) {
                throw new BridgeException(422, 'invalid_acting_as', "`acting_as` has an unknown key `{$key}`.");
            }
        }
        $guards = array_values(array_filter((array) $this->config->get('cognate-bridge.auth.guards', ['web']), 'is_string'));
        $guard = $value['guard'] ?? ($guards[0] ?? 'web');
        if (! is_string($guard) || ! in_array($guard, $guards, true)) {
            throw BridgeException::forbidden('guard_not_allowed', 'This guard is not listed in cognate-bridge.auth.guards.');
        }
        $id = $value['id'] ?? null;
        if (! (is_int($id) || (is_string($id) && $id !== '' && strlen($id) <= 191))) {
            throw new BridgeException(422, 'invalid_acting_as', '`acting_as.id` must be an integer or a non-empty string.');
        }

        return ['guard' => $guard, 'id' => $id];
    }

    /**
     * Runs `$callback` as the user `$actingAs` names, or as a guest when it is null. An ID that
     * names no user is `404 acting_as_not_found`: a call never falls back to a guest because its
     * user is gone.
     *
     * @param  array{guard: string, id: int|string}|null  $actingAs
     */
    public function run(?array $actingAs, Closure $callback): mixed
    {
        /** @var AuthFactory&\Illuminate\Auth\AuthManager $auth */
        $auth = $this->app->make(AuthFactory::class);
        $previousDefault = $auth->getDefaultDriver();
        $guards = array_values(array_filter((array) $this->config->get('cognate-bridge.auth.guards', ['web']), 'is_string'));

        // Whatever an earlier request in this worker left on the guards, this call starts clean.
        $this->forget($auth, $guards);
        if ($actingAs === null) {
            try {
                return $callback();
            } finally {
                $this->forget($auth, $guards);
            }
        }

        $guard = $auth->guard($actingAs['guard']);
        $user = method_exists($guard, 'getProvider') ? $guard->getProvider()?->retrieveById($actingAs['id']) : null;
        if (! $user instanceof Authenticatable) {
            throw new BridgeException(404, 'acting_as_not_found', 'The user named in `acting_as` does not exist.');
        }

        $auth->shouldUse($actingAs['guard']);
        $guard->setUser($user);
        try {
            return $callback();
        } finally {
            $this->forget($auth, $guards);
            $auth->shouldUse($previousDefault);
        }
    }

    /**
     * @param  list<string>  $guards
     */
    private function forget(AuthFactory $auth, array $guards): void
    {
        foreach ($guards as $name) {
            try {
                $guard = $auth->guard($name);
                if (method_exists($guard, 'forgetUser')) {
                    $guard->forgetUser();
                }
            } catch (\Throwable) {
            }
        }
    }
}
