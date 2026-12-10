<?php

declare(strict_types=1);

/*
 * Runs in the app's directory (the work copy): boots the app the way `artisan` does and prints,
 * as JSON, what cognate-facts needs to place each model in the central or the tenant schema
 * (TenantSchema): the tenancy config (stancl/tenancy's keys: the central connection's name, the
 * tenant migration paths, the tenant and domain models) and each given model's connection name
 * (getConnectionName(): an explicit `$connection`, or a trait such as stancl's CentralConnection).
 * No database is touched.
 *
 * Input: argv[1], a JSON file with the list of model classes.
 * Output: {tenancy: bool, central_connection, central_models[], migration_paths[] (absolute),
 * connections{class: name|null}, failed{class: exception class}}.
 */

define('LARAVEL_START', microtime(true));

$root = getcwd();
require $root.'/vendor/autoload.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$classes = json_decode((string) file_get_contents($argv[1] ?? ''), true);
$config = $app->make('config')->get('tenancy');
$tenancy = is_array($config) ? $config : [];

$central = $tenancy['database']['central_connection'] ?? null;
$models = [];
foreach ([$tenancy['tenant_model'] ?? null, $tenancy['domain_model'] ?? null, $tenancy['models']['tenant'] ?? null, $tenancy['models']['domain'] ?? null] as $model) {
    if (is_string($model) && $model !== '') {
        $models[] = ltrim($model, '\\');
    }
}

// As `php artisan migrate` reads --path: relative to the app root unless --realpath is set.
$parameters = is_array($tenancy['migration_parameters'] ?? null) ? $tenancy['migration_parameters'] : [];
$realpath = (bool) ($parameters['--realpath'] ?? false);
$paths = [];
foreach ((array) ($parameters['--path'] ?? []) as $path) {
    if (is_string($path) && $path !== '') {
        $paths[] = $realpath ? $path : $app->basePath($path);
    }
}

$connections = [];
$failed = [];
foreach (is_array($classes) ? $classes : [] as $class) {
    if (! is_string($class)) {
        continue;
    }
    try {
        $connections[$class] = (new $class())->getConnectionName();
    } catch (Throwable $e) {
        $failed[$class] = $e::class;
    }
}

echo json_encode([
    'tenancy' => $tenancy !== [],
    'central_connection' => is_string($central) ? $central : null,
    'central_models' => array_values(array_unique($models)),
    'migration_paths' => $paths,
    'connections' => (object) $connections,
    'failed' => (object) $failed,
], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
