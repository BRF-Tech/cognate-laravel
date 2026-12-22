<?php

declare(strict_types=1);

namespace Cognate\Audit\Facts;

use Closure;
use ReflectionProperty;
use Throwable;

/**
 * A route's middleware as the router runs it, every group and alias resolved
 * (`Router::gatherRouteMiddleware`, laravel/framework 13.45 src/Illuminate/Routing/Router.php:845),
 * for route-wheres.php's `middleware_expanded`: a throttle inside a group (`throttleApi()` puts
 * `ThrottleRequests:api` in the api group) shows only there, never in route:list's names.
 *
 * The router knows the groups and aliases only once the HTTP kernel exists: its constructor
 * syncs them to the router (src/Illuminate/Foundation/Http/Kernel.php:123-128,
 * syncMiddlewareToRouter at :519), and bootstrap/app.php's withMiddleware() applies its
 * configuration when the kernel is resolved (src/Illuminate/Foundation/Configuration/
 * ApplicationBuilder.php:259-261, afterResolving(HttpKernel)). php-facts runs under the console
 * kernel, so route-wheres.php builds the HTTP kernel once (its constructor only: no request, no
 * middleware runs), before the providers boot: what they add to the router stays. Every failure
 * leaves the field out, so the connector's table compiler treats the route as possibly throttled:
 * never "known, no throttle" by mistake.
 */
final class RouteMiddleware
{
    /** The stderr line route-wheres.php writes when no route can have the field. */
    public const WARNING = 'cognate-facts middleware_expanded: ';

    /**
     * Builds the HTTP kernel with `$make`; null when it worked, otherwise why no route gets
     * `middleware_expanded` (an app's afterResolving hook can throw).
     */
    public static function kernel(Closure $make): ?string
    {
        try {
            $make();

            return null;
        } catch (Throwable $e) {
            return 'the HTTP kernel could not be built ('.self::classOf($e).'), so no route has middleware_expanded';
        }
    }

    /**
     * The route's resolved middleware (closures as `Closure`), or null when any entry is still a
     * group or an alias (no namespace: the router didn't resolve it) or gathering throws.
     *
     * @param  object  $router  the router (`gatherRouteMiddleware(Route): array`)
     * @return list<string>|null
     */
    public static function expand(object $router, object $route): ?array
    {
        try {
            $gathered = $router->gatherRouteMiddleware($route);
        } catch (Throwable) {
            return null;
        }
        $expanded = [];
        foreach ($gathered as $middleware) {
            if ($middleware instanceof Closure) {
                $expanded[] = 'Closure';

                continue;
            }
            if (! is_string($middleware) || ! str_contains(explode(':', $middleware, 2)[0], '\\')) {
                return null;
            }
            $expanded[] = $middleware;
        }

        return $expanded;
    }

    /**
     * The middleware the HTTP kernel runs on every request, and the router's groups and aliases
     * (http-middleware.php's output). A kernel whose list can't be read throws, and the facts then
     * leave the whole field out.
     *
     * @return array{global: list<string>, groups: object, aliases: object}
     */
    public static function http(object $kernel, object $router): array
    {
        // Laravel 10's kernel has no getter.
        $global = method_exists($kernel, 'getGlobalMiddleware')
            ? $kernel->getGlobalMiddleware()
            : (new ReflectionProperty($kernel, 'middleware'))->getValue($kernel);

        return [
            'global' => self::names($global),
            'groups' => (object) array_map(self::names(...), $router->getMiddlewareGroups()),
            'aliases' => (object) array_map(self::name(...), $router->getMiddleware()),
        ];
    }

    /**
     * @param  array<mixed>  $middleware
     * @return list<string>
     */
    private static function names(array $middleware): array
    {
        return array_map(self::name(...), array_values($middleware));
    }

    private static function name(mixed $middleware): string
    {
        return is_string($middleware) ? $middleware : 'Closure';
    }

    /**
     * The first named class of an exception (an anonymous class's name holds a file path).
     */
    private static function classOf(Throwable $e): string
    {
        $class = new \ReflectionClass($e);
        while ($class->isAnonymous() && ($parent = $class->getParentClass()) !== false) {
            $class = $parent;
        }

        return $class->getName();
    }
}
