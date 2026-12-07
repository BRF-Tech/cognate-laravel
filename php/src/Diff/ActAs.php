<?php

declare(strict_types=1);

namespace Cognate\Diff;

use Closure;
use Throwable;

/**
 * The replay shim: lets `cargo cognate diff` replay a recorded request as the user the test
 * acted as, at the clock time the test saw.
 *
 *  - `X-Cognate-Replay-Act-As: <guard>:<id>` sets that user on the guard (like actingAs(): the guard
 *    also becomes the default one). The user is loaded through the guard's user provider.
 *  - `X-Cognate-Replay-Now: <ISO 8601>` freezes Carbon's clock for the request.
 *  - `X-Cognate-Replay-Config: <JSON object>` applies the config keys the recorded test changed before
 *    the request (`config([...])`), for this request only, with this copy's storage and base
 *    path in place of the `{storage_path}` and `{base_path}` tokens: a secret key, or an absolute
 *    path (the recording carries the app's own paths only as tokens), refuses the request.
 *  - `X-Cognate-Replay-Http-Fakes: <base64 JSON list>` answers the request's HTTP client calls with what
 *    the recording faked for them, in order (`Http::fake()`); any other call is refused
 *    (`Http::preventStrayRequests()`).
 *  - `X-Cognate-Replay-Token` must carry the token of this copy's `.cognate-diff-replay` marker.
 *
 * DiffServiceProvider registers this middleware only in a replay copy (see ReplayGuard for
 * the process checks); here every request that carries a replay or bridge header
 * (ReplayGuard::REPLAY_HEADERS, BRIDGE_HEADERS; never the connector's own) must also pass
 * the request checks (loopback peer, no forwarding header, the token), or it is answered 403
 * with `X-Cognate-Replay-Diff-Error` and never reaches the app. Those headers are removed
 * before the app sees the request.
 */
final class ActAs
{
    public function __construct(private readonly string $token) {}

    /**
     * Whether `$given` is this copy's replay token (constant time). The bridge's `auth/user`
     * answers a replay's act-as on a guard only PHP logs users in to only when it is.
     */
    public function acceptsToken(string $given): bool
    {
        return $given !== '' && hash_equals($this->token, $given);
    }

    /**
     * @param \Illuminate\Http\Request $request
     */
    public function handle($request, Closure $next): mixed
    {
        $ours = [];
        foreach (array_keys($request->headers->all()) as $name) {
            if (ReplayGuard::isReplayHeader((string) $name)) {
                $ours[] = strtolower((string) $name);
            }
        }
        if ($ours === [] || self::isBridgeEndpoint($request)) {
            return $next($request);
        }

        $problem = ReplayGuard::requestProblem($request->server->all(), $request->headers->all(), $this->token);
        if ($problem !== null) {
            return self::refuse($problem);
        }

        $now = $request->headers->get(ReplayGuard::NOW_HEADER);
        $actAs = $request->headers->get(ReplayGuard::ACT_AS_HEADER);
        $config = $request->headers->get(ReplayGuard::CONFIG_HEADER);
        $httpFakes = $request->headers->get(ReplayGuard::HTTP_FAKES_HEADER);
        foreach ($ours as $name) {
            $request->headers->remove($name);
        }

        // Before the identity: the test changed the config before its request, so the guard
        // lookup below sees it too. The PHP process serves one request at a time (`php -S`), so
        // nothing carries over to the next request.
        if (is_string($config) && $config !== '') {
            [$problem, $overrides] = ReplayGuard::parseConfig($config);
            if ($problem !== null) {
                return self::refuse($problem);
            }
            if ($overrides !== []) {
                // The app's own paths came as tokens: this target's storage and base path.
                $storage = app()->storagePath();
                $base = app()->basePath();
                config(array_map(static fn (mixed $value): mixed => ReplayGuard::localConfigValue($value, $storage, $base), $overrides));
            }
        }
        $fakes = [];
        if (is_string($httpFakes) && $httpFakes !== '') {
            $fakes = ReplayGuard::decodeHttpFakes($httpFakes);
            if ($fakes === null) {
                return self::refuse('X-Cognate-Replay-Http-Fakes is not base64 of a JSON list');
            }
        }
        self::fakeHttp($fakes);

        if (is_string($now) && $now !== '') {
            try {
                $time = \Illuminate\Support\Carbon::parse($now);
            } catch (Throwable) {
                return self::refuse('X-Cognate-Replay-Now is not a date: '.$now);
            }
            \Illuminate\Support\Carbon::setTestNow($time);
            if (class_exists(\Carbon\CarbonImmutable::class)) {
                \Carbon\CarbonImmutable::setTestNow($time->toImmutable());
            }
        }

        if (is_string($actAs) && $actAs !== '') {
            $problem = self::actAs($actAs);
            if ($problem !== null) {
                return self::refuse($problem);
            }
        }

        return $next($request);
    }

    /**
     * A request to the bridge's own endpoints (`/_cognate-bridge/call`, ...): its replay and bridge headers
     * are the bridge's signature, which the bridge checks itself. A forwarded request never gets
     * here as one: ForwardedRequests runs first and hands on the browser's request, with the
     * replay headers the Rust app signed into its envelope.
     *
     * @param \Illuminate\Http\Request $request
     */
    private static function isBridgeEndpoint($request): bool
    {
        if (! config('cognate-bridge.enabled')) {
            return false;
        }
        $base = '/'.trim((string) config('cognate-bridge.prefix', '_cognate-bridge'), '/');
        $path = $request->getPathInfo();
        if ($path !== $base && ! str_starts_with($path, $base.'/')) {
            return false;
        }

        return $request->headers->has('X-Cognate-Bridge-Signature') && ! $request->headers->has(ReplayGuard::ACT_AS_HEADER);
    }

    private static function actAs(string $value): ?string
    {
        $parsed = ReplayGuard::parseActAs($value);
        if ($parsed === null) {
            return 'X-Cognate-Replay-Act-As must be <guard>:<id>';
        }
        [$name, $id] = $parsed;
        $guards = (array) config('auth.guards', []);
        if (! array_key_exists($name, $guards)) {
            return 'unknown guard '.$name;
        }
        $auth = app('auth');
        $guard = $auth->guard($name);
        $provider = method_exists($guard, 'getProvider') ? $guard->getProvider() : null;
        if ($provider === null) {
            $fallback = config('auth.guards.'.config('auth.defaults.guard').'.provider');
            $provider = is_string($fallback) ? $auth->createUserProvider($fallback) : null;
        }
        $user = $provider?->retrieveById(ctype_digit($id) ? (int) $id : $id);
        if ($user === null) {
            return 'act-as user '.$name.':'.$id.' not found in the database';
        }
        if (($guards[$name]['driver'] ?? null) === 'sanctum' && method_exists($user, 'withAccessToken') && class_exists(\Laravel\Sanctum\TransientToken::class)) {
            // What Sanctum::actingAs($user) does in a test: a token that can do everything.
            $user->withAccessToken(new \Laravel\Sanctum\TransientToken());
        }
        $guard->setUser($user);
        $auth->shouldUse($name);

        return null;
    }

    /**
     * The request's HTTP client calls get the answers the recording faked for it, in order (the
     * next one, when its method and URL are the call's); any other call is a stray request,
     * which `Http::preventStrayRequests()` refuses. A replayed request without answers gets
     * none: the copy never sends a request to the network.
     *
     * @param list<array<string, mixed>> $fakes
     */
    private static function fakeHttp(array $fakes): void
    {
        if (! class_exists(\Illuminate\Support\Facades\Http::class)) {
            return;
        }
        $queue = $fakes;
        \Illuminate\Support\Facades\Http::fake(static function ($request) use (&$queue) {
            $next = ReplayGuard::nextHttpFake($queue, (string) $request->method(), (string) $request->url());
            if ($next === null) {
                return null;
            }
            if (isset($next['connection_failed'])) {
                $message = (string) $next['connection_failed'];
                if (method_exists(\Illuminate\Http\Client\Factory::class, 'failedConnection')) {
                    return \Illuminate\Http\Client\Factory::failedConnection($message);
                }

                throw new \Illuminate\Http\Client\ConnectionException($message);
            }
            $body = $next['body'] ?? null;
            $bytes = is_array($body) ? (isset($body['base64']) ? (string) base64_decode((string) $body['base64']) : (string) ($body['text'] ?? '')) : '';

            return \Illuminate\Http\Client\Factory::response($bytes, (int) ($next['status'] ?? 200), (array) ($next['headers'] ?? []));
        });
        \Illuminate\Support\Facades\Http::preventStrayRequests();
    }

    private static function refuse(string $reason): mixed
    {
        return response()->json(['error' => 'cognate-diff replay refused: '.$reason], 403, [ReplayGuard::ERROR_HEADER => $reason]);
    }
}
