<?php

declare(strict_types=1);

/*
 * Runs in the app's directory (the work copy): boots the app the way `artisan` does and prints,
 * as JSON, every route the router holds, in the order the router tries them, with its `where()`
 * constraints. `route:list --json` sorts the routes by URI and doesn't print the constraints;
 * the generator needs both (a constraint decides which route answers, and the first match wins).
 *
 * Output: [{order, domain, methods[], uri, wheres{param: regex}, fallback, excluded_middleware[],
 * scheme, defaults[[key, value]], middleware_expanded[]}]. `order` is the position PHP tries the
 * route at: registration order, with fallback routes last (the RouteCollection matches them
 * after every other route).
 * `excluded_middleware` is what the route leaves out (`->withoutMiddleware(..)`), which
 * `route:list` doesn't print either: the generator needs it for the CSRF middleware.
 * `scheme` is `http` or `https` when the route's action restricts it to one (Laravel's
 * SchemeValidator), null otherwise. `middleware_expanded` is the route's middleware with every
 * group and alias resolved, as the router runs it (RouteMiddleware): a throttle inside a group
 * (`throttleApi()`) is visible there, and not in route:list's names. A route whose middleware
 * can't be resolved has no `middleware_expanded`; when the HTTP kernel can't be built, no route
 * has it, and the reason goes to stderr after RouteMiddleware::WARNING. `defaults` are the
 * route's `defaults()` as pairs, in the order the route set them: the router passes them to the
 * action after the parameters the path matched (RouteParameterBinder::replaceDefaults), and
 * PHP passes the parameters by position. A value that isn't a scalar or null is written as
 * {"type": ..}.
 */

define('LARAVEL_START', microtime(true));

$root = getcwd();
require $root.'/vendor/autoload.php';
if (! class_exists(Cognate\Audit\Facts\RouteMiddleware::class, false)) {
    require __DIR__.'/RouteMiddleware.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

// The groups and aliases reach the router when the HTTP kernel is built (RouteMiddleware).
$unavailable = Cognate\Audit\Facts\RouteMiddleware::kernel(static fn () => $app->make(Illuminate\Contracts\Http\Kernel::class));
if ($unavailable !== null) {
    fwrite(STDERR, Cognate\Audit\Facts\RouteMiddleware::WARNING.$unavailable."\n");
}

$router = $app->make('router');
$routes = [];
$fallbacks = [];
foreach ($router->getRoutes()->getRoutes() as $route) {
    if ($route->isFallback) {
        $fallbacks[] = $route;
    } else {
        $routes[] = $route;
    }
}

$out = [];
$order = 0;
foreach ([...$routes, ...$fallbacks] as $route) {
    $wheres = [];
    foreach ($route->wheres as $parameter => $pattern) {
        if (is_string($parameter) && is_string($pattern)) {
            $wheres[$parameter] = $pattern;
        }
    }
    ksort($wheres);
    $entry = [
        'order' => $order,
        'domain' => $route->getDomain(),
        'methods' => $route->methods(),
        'uri' => $route->uri(),
        'wheres' => (object) $wheres,
        'fallback' => (bool) $route->isFallback,
        'excluded_middleware' => array_values(array_filter($route->excludedMiddleware(), 'is_string')),
        'scheme' => $route->httpOnly() ? 'http' : ($route->secure() ? 'https' : null),
        'defaults' => array_map(
            static fn (int|string $key, mixed $value): array => [(string) $key, is_scalar($value) || $value === null ? $value : ['type' => get_debug_type($value)]],
            array_keys($route->defaults),
            array_values($route->defaults),
        ),
    ];
    $expanded = $unavailable === null ? Cognate\Audit\Facts\RouteMiddleware::expand($router, $route) : null;
    if ($expanded !== null) {
        $entry['middleware_expanded'] = $expanded;
    }
    $out[] = $entry;
    $order++;
}

echo json_encode($out, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
