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
use Symfony\Component\HttpFoundation\InputBag;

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

    /**
     * The visitor with the remember-me cookie of the default guard, when the browser sent one. Laravel's
     * database handler asks who is logged in while it saves, and that logs the visitor in from the
     * cookie: in the row, and with a Login event, but too late for the session's data and its cookie.
     *
     * @param  array<string, string>  $cookies  as the browser sent them
     */
    public static function remembering(App $app, Request $visitor, array $cookies): Request
    {
        $guard = $app->make(Factory::class)->guard();
        $name = $guard instanceof SessionGuard && get_class($guard) === SessionGuard::class ? $guard->getRecallerName() : null;
        if ($name === null || ! isset($cookies[$name])) {
            return $visitor;
        }
        $visitor = clone $visitor;
        $visitor->cookies = new InputBag(array_filter(BrowserCookies::decrypt($app, [$name => $cookies[$name]]), 'is_string'));

        return $visitor;
    }

    /** The app's guard `$name` on this session and this request, with nothing of the bridge's request. */
    public static function guard(App $app, SessionGuard $guard, string $name, Store $store, ?Request $request): SessionGuard
    {
        $keyed = method_exists($guard, 'hashPasswordForCookie') ? ['hashKey' => $app->make('config')->get('app.key')] : [];

        return new SessionGuard($name, $guard->getProvider(), $store, $request, ...$keyed);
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
        $own = new RequestGuard(static fn () => null, $request);
        if ($guard instanceof SessionGuard) {
            $own = self::guard($app, $guard, $auth->getDefaultDriver(), $store, $request);
            if ($store->get($own->getName()) === null && $request->cookies->has($own->getRecallerName()) && $guard->getDispatcher() !== null) {
                $own->setDispatcher($guard->getDispatcher());
            }
        }
        $visitor->instance(Guard::class, $own);
        $handler->setContainer($visitor);
        try {
            $store->save();
        } finally {
            $handler->setContainer($app);
        }
    }
}