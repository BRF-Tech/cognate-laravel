<?php

declare(strict_types=1);

/*
 * Records what the collector's two sources say about the listeners of the models of `app/`, each
 * registered another way: `artisan model:show` for each model, and php/src/Audit/Facts/events.php.
 * Writes listener-facts.json's entry for one Laravel major:
 *
 *   php record.php <a copy of app/ with vendor/> <php/src/Audit/Facts/events.php>
 *
 * `facts` is a php-facts document. `wildcards` is, per wildcard pattern a further provider
 * registers, `laravel.events` then, and whether any model's `observers` changed.
 */

[, $app, $script] = $argv;
chdir($app);
foreach (['bootstrap/cache', 'storage/framework/views', 'storage/framework/cache', 'storage/logs'] as $dir) {
    is_dir($dir) || mkdir($dir, 0777, true);
}
$env = ['DB_CONNECTION' => 'sqlite', 'DB_DATABASE' => ':memory:', 'APP_ENV' => 'local'] + getenv();
$run = static function (string ...$command) use ($env): stdClass {
    $p = proc_open([PHP_BINARY, ...$command], [1 => ['pipe', 'w'], 2 => STDERR], $pipes, null, $env);
    $out = stream_get_contents($pipes[1]);
    proc_close($p);

    return json_decode($out, false, 512, JSON_THROW_ON_ERROR);
};
$models = static function () use ($run): array {
    $out = [];
    foreach (glob('app/Models/*.php') as $file) {
        $class = 'App\\Models\\'.basename($file, '.php');
        $raw = $run('artisan', 'model:show', $class, '--json');
        $out[] = ['class' => $class, 'raw' => ['class' => $class, 'table' => $raw->table, 'attributes' => [], 'relations' => [], 'events' => $raw->events, 'observers' => $raw->observers]];
    }

    return $out;
};

$plain = $models();
$facts = [
    'schema' => 'cognate.php-facts/1',
    'laravel' => [
        'routes' => [],
        'models' => $plain,
        'providers' => ['App\\Providers\\AppServiceProvider'],
        'events' => $run($script),
    ],
];
$providers = file_get_contents('bootstrap/providers.php');
$wildcards = [];
foreach (['eloquent.*', 'eloquent.saving: *'] as $pattern) {
    file_put_contents('app/Providers/WildcardProvider.php', "<?php\n\nnamespace App\\Providers;\n\nclass WildcardProvider extends \\Illuminate\\Support\\ServiceProvider\n{\n    public function boot(): void\n    {\n        \\Illuminate\\Support\\Facades\\Event::listen('{$pattern}', fn () => null);\n    }\n}\n");
    file_put_contents('bootstrap/providers.php', str_replace('];', "    App\\Providers\\WildcardProvider::class,\n];", $providers));
    $wildcards[$pattern] = ['events' => $run($script), 'observers_changed' => $models() != $plain];
}
unlink('app/Providers/WildcardProvider.php');
file_put_contents('bootstrap/providers.php', $providers);

require 'vendor/autoload.php';
echo json_encode([
    'laravel' => Illuminate\Foundation\Application::VERSION,
    'php' => PHP_VERSION,
    'facts' => $facts,
    'wildcards' => $wildcards,
], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR), "\n";
