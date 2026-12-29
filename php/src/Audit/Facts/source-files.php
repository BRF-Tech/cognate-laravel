<?php

declare(strict_types=1);

/*
 * Runs in the app's directory (the work copy): boots the app and prints, as a JSON list, the app's
 * own PHP files the facts depend on, relative to the app. Those are the files PHP ran to start the
 * app (its bootstrap, configuration, service providers and routes), and the ones that declare what
 * the facts describe: the routes' actions and form requests, the middleware, the event listeners
 * and the models, with their parent classes and traits. Files under vendor/ are left out.
 *
 * Arguments: a JSON file with a list of more classes to read (the models), and `web` to start the
 * app as http-middleware.php does. A provider may load other files in each case.
 *
 * Reading a class only declares it. No request is handled.
 */

define('LARAVEL_START', microtime(true));

$web = ($argv[2] ?? '') === 'web';
if ($web) {
    foreach (['APP_RUNNING_IN_CONSOLE' => 'false', 'APP_ENV' => 'production'] as $key => $value) {
        $_SERVER[$key] = $_ENV[$key] = $value;
        putenv($key.'='.$value);
    }
}

$root = getcwd();
require $root.'/vendor/autoload.php';

$app = require $root.'/bootstrap/app.php';
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);
if ($web) {
    $app->instance('request', Illuminate\Http\Request::create('http://localhost/'));
    $kernel->bootstrap();
} else {
    $app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
}

$declare = static function (mixed $class): void {
    if (! is_string($class) || $class === '') {
        return;
    }
    try {
        class_exists($class) || interface_exists($class);
    } catch (Throwable) {
        // A class that can't be loaded is no source of the facts.
    }
};

foreach (json_decode((string) file_get_contents($argv[1]), true) ?: [] as $class) {
    $declare($class);
}

$router = $app->make('router');
foreach ($router->getRoutes()->getRoutes() as $route) {
    try {
        $middleware = $router->gatherRouteMiddleware($route);
    } catch (Throwable) {
        $middleware = [];
    }
    foreach ($middleware as $entry) {
        $declare(is_string($entry) ? explode(':', $entry, 2)[0] : null);
    }
    $action = $route->getAction('uses');
    if ($action instanceof Closure) {
        $function = new ReflectionFunction($action);
    } else {
        [$class, $method] = array_pad(explode('@', is_string($action) ? $action : '', 2), 2, '__invoke');
        $declare($class);
        if (! method_exists($class, $method)) {
            continue;
        }
        $function = new ReflectionMethod($class, $method);
    }
    foreach ($function->getParameters() as $parameter) {
        $type = $parameter->getType();
        if ($type instanceof ReflectionNamedType && ! $type->isBuiltin()) {
            $declare($type->getName());
        }
    }
}

$global = method_exists($kernel, 'getGlobalMiddleware') ? $kernel->getGlobalMiddleware() : [];
foreach ([$global, $router->getMiddleware(), ...array_values($router->getMiddlewareGroups())] as $names) {
    foreach ($names as $entry) {
        $declare(is_string($entry) ? explode(':', $entry, 2)[0] : null);
    }
}

$dispatcher = $app->make('events');
if ($dispatcher instanceof Illuminate\Events\Dispatcher) {
    foreach ($dispatcher->getRawListeners() as $event => $listeners) {
        $declare($event);
        foreach ($listeners as $listener) {
            if (is_array($listener)) {
                $listener = $listener[0] ?? null;
            }
            $declare(is_string($listener) ? explode('@', $listener, 2)[0] : null);
        }
    }
}
foreach ($app->getDeferredServices() as $provider) {
    $declare($provider);
}

$base = rtrim(str_replace('\\', '/', (string) realpath($root)), '/').'/';
$files = [];
foreach (get_included_files() as $file) {
    $file = str_replace('\\', '/', (string) realpath($file));
    if (! str_starts_with($file, $base)) {
        continue;
    }
    $file = substr($file, strlen($base));
    // Compiled views and caches are not sources.
    if (preg_match('#^(vendor|storage|bootstrap/cache)/#', $file) !== 1) {
        $files[] = $file;
    }
}
sort($files, SORT_STRING);

echo json_encode($files, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
