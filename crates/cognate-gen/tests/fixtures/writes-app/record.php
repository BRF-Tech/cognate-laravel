<?php

declare(strict_types=1);

/*
 * What PHP answers on every route of this app, for tests/generate.rs (`writes_..` tests). Run
 * on a copy of app/ that has a vendor/ with laravel/framework and the writable directories
 * bootstrap/cache and storage/framework/{cache,views,sessions}:
 *
 *   php8.3 record.php <copy, Laravel 12> > answers-laravel-12.json
 *   php8.4 record.php <copy, Laravel 13> > answers-laravel-13.json
 *
 * Each route is asked of an application and a database (schema.sql) of its own. The `fills`
 * routes are asked again with the two switches an app can turn on for every model:
 * `Model::preventSilentlyDiscardingAttributes()` (`strict`) and `Model::unguard()`
 * (`unguarded`). `keys` is `isFillable()` of each model `fills` writes, key by key.
 */

use Illuminate\Database\Eloquent\Model;

const KEYS = ['id', 'label', 'note', 'rank', 'Rank', 'RANK', 'Label', 'created_at', 'ghost', '_ghost', 'note->a'];

$base = realpath($argv[1]);
foreach (['APP_ENV=production', 'APP_DEBUG=false', 'CACHE_STORE=array', 'SESSION_DRIVER=array', 'LOG_CHANNEL=null', 'DB_CONNECTION=sqlite', 'DB_DATABASE=:memory:'] as $pair) {
    putenv($pair);
    [$name, $value] = explode('=', $pair, 2);
    $_ENV[$name] = $_SERVER[$name] = $value;
}
require $base.'/vendor/autoload.php';
spl_autoload_register(function (string $class) use ($base): void {
    $file = $base.'/app/'.str_replace('\\', '/', substr($class, 4)).'.php';
    if (str_starts_with($class, 'App\\') && is_file($file)) {
        require $file;
    }
});

$ask = function (array $case, string $mode) use ($base): array {
    $app = require $base.'/bootstrap/app.php';
    $kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);
    $kernel->bootstrap();
    $app->make('db')->connection()->unprepared(file_get_contents(__DIR__.'/schema.sql'));
    Model::preventSilentlyDiscardingAttributes($mode === 'strict');
    Model::unguard($mode === 'unguarded');
    $request = Illuminate\Http\Request::create("/api/{$case['group']}/{$case['case']}/{$case['case']}", server: ['HTTP_ACCEPT' => 'application/json']);
    $response = $kernel->handle($request);
    $answer = ['status' => $response->getStatusCode(), 'body' => $response->getContent()];
    $app->flush();

    return $answer;
};

$out = ['laravel' => Illuminate\Foundation\Application::VERSION, 'php' => PHP_VERSION, 'answers' => [], 'strict' => [], 'unguarded' => [], 'keys' => []];
foreach (json_decode(file_get_contents(__DIR__.'/cases.json'), true) as $case) {
    $name = "{$case['group']}/{$case['case']}";
    $out['answers'][$name] = $ask($case, '');
    if ($case['group'] === 'fills') {
        $out['strict'][$name] = $ask($case, 'strict');
        $out['unguarded'][$name] = $ask($case, 'unguarded');
    }
}

$app = require $base.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
$app->make('db')->connection()->unprepared(file_get_contents(__DIR__.'/schema.sql'));
Model::preventSilentlyDiscardingAttributes(false);
Model::unguard(false);
foreach (['Narrow', 'Fenced', 'Shut', 'Marked', 'Walled', 'Opened', 'Stamped'] as $model) {
    $class = 'App\\Models\\'.$model;
    foreach (KEYS as $key) {
        $out['keys'][$model][$key] = (new $class)->totallyGuarded() ? 'throws' : ((new $class)->isFillable($key) ? 'kept' : 'dropped');
    }
}
echo json_encode($out, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES), "\n";
