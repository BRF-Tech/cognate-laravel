<?php

declare(strict_types=1);

/*
 * Runs in the app's directory (the work copy): boots the app the way a web request does and
 * prints, as JSON, the middleware the HTTP kernel and the router hold (RouteMiddleware::http).
 *
 * Output: {"global": [..], "groups": {name: [..]}, "aliases": {name: class}, "settings": {..}}, a
 * closure as `Closure`. `global` is in the order PHP runs it; `settings` is how the app configures
 * Laravel's own middleware (MiddlewareSettings).
 *
 * The order matters. A web request builds the HTTP kernel first and boots the service providers
 * after it (Application::handleRequest, then Kernel::sendRequestThroughRouter: laravel/framework
 * 12.x src/Illuminate/Foundation/Http/Kernel.php:168-170, 13.x :170-172). The kernel's constructor
 * writes the groups and aliases to the router, so a kernel built after the providers would take
 * out what they added (`Route::pushMiddlewareToGroup()`, `Route::aliasMiddleware()`).
 *
 * APP_RUNNING_IN_CONSOLE is false and APP_ENV is production here: a package may register its
 * middleware only for a web request, or leave it out of a local app. No request is handled, so
 * what a middleware or a provider adds for some requests only isn't here.
 *
 * An app that doesn't boot is one line on stderr and exit code 1, before Laravel's own handler,
 * which needs a booted app to render an error and would hide the first one behind another.
 */

use Cognate\Audit\Facts\MiddlewareSettings;
use Cognate\Audit\Facts\RouteMiddleware;

define('LARAVEL_START', microtime(true));

foreach (['APP_RUNNING_IN_CONSOLE' => 'false', 'APP_ENV' => 'production'] as $key => $value) {
    $_SERVER[$key] = $_ENV[$key] = $value;
    putenv($key.'='.$value);
}

$root = getcwd();
require $root.'/vendor/autoload.php';
if (! class_exists(RouteMiddleware::class, false)) {
    require __DIR__.'/RouteMiddleware.php';
    require __DIR__.'/MiddlewareSettings.php';
}

try {
    $app = require $root.'/bootstrap/app.php';
    $kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);
    $app->instance('request', Illuminate\Http\Request::create('http://localhost/'));
    $kernel->bootstrap();
    $json = json_encode([
        ...RouteMiddleware::http($kernel, $app->make('router')),
        'settings' => MiddlewareSettings::read($app->make('config')),
    ], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
} catch (Throwable $e) {
    fwrite(STDERR, 'the app did not boot as for a web request: '.$e::class.': '.$e->getMessage().' ('.$e->getFile().':'.$e->getLine().")\n");
    exit(1);
}

echo $json;
