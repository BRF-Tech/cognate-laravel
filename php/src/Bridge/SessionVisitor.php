<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Auth\RequestGuard;
use Illuminate\Auth\SessionGuard;
use Illuminate\Container\Container;
use Illuminate\Contracts\Auth\Factory;
use Illuminate\Contracts\Auth\Guard;
use Illuminate\Contracts\Container\Container as App;
use Illuminate\Http\Request;
use Illuminate\Session\DatabaseSessionHandler;
use Illuminate\Session\Store;

/** The request Laravel's database session handler should see during this save. */
final class SessionVisitor
{
    public static function request(mixed $client): Request
    {
        // Older callers have no visitor information. Never substitute the RPC peer.
        if ($client === null) {
            return new Request;
        }
        $ip = is_array($client) ? ($client['ip'] ?? null) : null;
        $agent = is_array($client) ? ($client['user_agent'] ?? null) : null;
        if (! is_string($agent) || ($ip !== null && (! is_string($ip) || ! filter_var($ip, FILTER_VALIDATE_IP)))) {
            throw BridgeException::badRequest('The session client needs an IP address or null and a user agent string.');
        }

        // The target resolved the address with the application's trusted proxy configuration.
        // No forwarding header from either request participates in this second lookup.
        return new Request(server: ['REMOTE_ADDR' => $ip, 'HTTP_USER_AGENT' => $agent]);
    }

    public static function save(App $app, Store $store, Request $request): void
    {
        $handler = $store->getHandler();
        if (! $handler instanceof DatabaseSessionHandler) {
            $store->save();

            return;
        }

        // Use the guard's own id() on this store, including after a session rotation.
        // Never authenticate the bridge request or take a user ID from its caller.
        $auth = $app->make(Factory::class);
        $guard = $auth->guard();
        $visitor = new Container;
        $visitor->instance('request', $request);
        $visitor->instance(Guard::class, $guard instanceof SessionGuard
            ? new SessionGuard($auth->getDefaultDriver(), $guard->getProvider(), $store)
            : new RequestGuard(static fn () => null, $request));
        $handler->setContainer($visitor);
        try {
            $store->save();
        } finally {
            $handler->setContainer($app);
        }
    }
}