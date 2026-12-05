<?php

declare(strict_types=1);

/*
 * Runs in the app's directory (the work copy): boots the app the way `artisan` does and prints,
 * as JSON, every route the router holds, in the order the router tries them, with its `where()`
 * constraints. `route:list --json` sorts the routes by URI and doesn't print the constraints;
 * the generator needs both (a constraint decides which route answers, and the first match wins).
 *
 * Output: [{order, domain, methods[], uri, wheres{param: regex}, fallback}]. `order` is the
 * position PHP tries the route at: registration order, with fallback routes last (the
 * RouteCollection matches them after every other route).
 */

define('LARAVEL_START', microtime(true));

$root = getcwd();
require $root.'/vendor/autoload.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$routes = [];
$fallbacks = [];
foreach ($app->make('router')->getRoutes()->getRoutes() as $route) {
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
    $out[] = [
        'order' => $order,
        'domain' => $route->getDomain(),
        'methods' => $route->methods(),
        'uri' => $route->uri(),
        'wheres' => (object) $wheres,
        'fallback' => (bool) $route->isFallback,
    ];
    $order++;
}

echo json_encode($out, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
