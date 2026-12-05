<?php

declare(strict_types=1);

/*
 * Runs in the app's directory (the work copy): boots the app the way `artisan` does and prints,
 * as JSON, the app's own service providers the application loaded, in the order it registered
 * them (their `register()` ran in this order, then their `boot()`). Packages' providers (under
 * `vendor/`) are left out: their code isn't the app's. A module system that registers providers
 * at run time (nwidart/laravel-modules reads `modules_statuses.json`) is followed as it ran.
 *
 * The generator replays what this code leaves in the container's singletons, such as a registry
 * that each module's provider fills in `boot()`.
 *
 * Output: ["App\\Providers\\AppServiceProvider", ...].
 */

define('LARAVEL_START', microtime(true));

$root = getcwd();
require $root.'/vendor/autoload.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$base = rtrim(str_replace('\\', '/', (string) realpath($root)), '/').'/';
$vendor = $base.'vendor/';

$out = [];
foreach (array_keys($app->getLoadedProviders()) as $class) {
    $file = (new ReflectionClass($class))->getFileName();
    if (! is_string($file)) {
        continue;
    }
    $file = str_replace('\\', '/', (string) realpath($file));
    if (str_starts_with($file, $base) && ! str_starts_with($file, $vendor)) {
        $out[] = $class;
    }
}

echo json_encode($out, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
