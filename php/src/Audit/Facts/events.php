<?php

declare(strict_types=1);

/*
 * Runs in the app's directory (the work copy): boots the app the way `artisan` does and prints,
 * as JSON, the listeners the event dispatcher holds for each of the app's own event classes, in
 * the order it calls them. That is what PHP runs when the app dispatches the event: listeners
 * registered with `Event::listen()` in a provider and listeners found by event discovery
 * (`app/Listeners`) both end up here, and one found both ways is held, and called, twice.
 * Events of packages (under `vendor/`) and string events are left out. Wildcard listeners
 * (`Event::listen('orders.*', ..)`) are listed with their pattern.
 *
 * Output: {"events": {"App\\Events\\Paid": [{"class": "App\\Listeners\\Notify", "method": "handle",
 * "queued": false}, {"closure": "app/Providers/AppServiceProvider.php:31"}]}, "wildcards": ["orders.*"]}
 */

define('LARAVEL_START', microtime(true));

$root = getcwd();
require $root.'/vendor/autoload.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$base = rtrim(str_replace('\\', '/', (string) realpath($root)), '/').'/';
$vendor = $base.'vendor/';

$appFile = static function (string $class) use ($base, $vendor): bool {
    if (! class_exists($class) && ! interface_exists($class)) {
        return false;
    }
    $file = (new ReflectionClass($class))->getFileName();
    if (! is_string($file)) {
        return false;
    }
    $file = str_replace('\\', '/', (string) realpath($file));

    return str_starts_with($file, $base) && ! str_starts_with($file, $vendor);
};

$relative = static function (string $file) use ($base): string {
    $file = str_replace('\\', '/', (string) realpath($file));

    return str_starts_with($file, $base) ? substr($file, strlen($base)) : $file;
};

$describe = static function (mixed $listener) use ($relative): array {
    if ($listener instanceof Closure) {
        $f = new ReflectionFunction($listener);
        $file = $f->getFileName();

        return ['closure' => (is_string($file) ? $relative($file) : '?').':'.$f->getStartLine()];
    }
    $class = null;
    $method = 'handle';
    if (is_string($listener)) {
        $parts = explode('@', $listener, 2);
        $class = $parts[0];
        if (isset($parts[1]) && $parts[1] !== '') {
            $method = $parts[1];
        }
    } elseif (is_array($listener) && count($listener) === 2) {
        $class = is_object($listener[0]) ? get_class($listener[0]) : (string) $listener[0];
        $method = (string) $listener[1];
    } elseif (is_object($listener)) {
        $class = get_class($listener);
        $method = '__invoke';
    }
    if (! is_string($class) || ! class_exists($class)) {
        return ['unknown' => is_string($listener) ? $listener : get_debug_type($listener)];
    }
    if ($method === 'handle' && ! method_exists($class, 'handle') && method_exists($class, '__invoke')) {
        $method = '__invoke';
    }

    return [
        'class' => ltrim($class, '\\'),
        'method' => $method,
        'queued' => is_subclass_of($class, Illuminate\Contracts\Queue\ShouldQueue::class),
    ];
};

$dispatcher = $app->make('events');
if (! $dispatcher instanceof Illuminate\Events\Dispatcher) {
    fwrite(STDERR, 'the event dispatcher is '.get_debug_type($dispatcher).", not Laravel's\n");
    exit(1);
}
$events = [];
foreach ($dispatcher->getRawListeners() as $event => $listeners) {
    if (! is_string($event) || ! $appFile($event)) {
        continue;
    }
    $list = [];
    foreach ($listeners as $listener) {
        $list[] = $describe($listener);
    }
    $events[ltrim($event, '\\')] = $list;
}
ksort($events);

$wildcards = [];
$property = new ReflectionProperty($dispatcher, 'wildcards');
foreach (array_keys((array) $property->getValue($dispatcher)) as $pattern) {
    $wildcards[] = (string) $pattern;
}
sort($wildcards);

echo json_encode(['events' => (object) $events, 'wildcards' => $wildcards], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
