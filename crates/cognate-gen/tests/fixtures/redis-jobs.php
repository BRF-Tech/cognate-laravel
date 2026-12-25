<?php

declare(strict_types=1);

/*
 * Writes redis-jobs.json: what Laravel answers the courier-app fixture's controller on the `redis`
 * queue, the jobs each request leaves in Redis, and the rows after a worker: with the server up, with a
 * Redis connection the configuration hasn't got, and with the server down. Run it from a Laravel app's
 * directory (one with vendor/ and Laravel's own config/database.php), with the redis extension,
 * APP_DEBUG=false, APP_KEY, and REDIS_PORT naming an empty server:
 *
 *   php crates/cognate-gen/tests/fixtures/redis-jobs.php > crates/cognate-gen/tests/fixtures/redis-jobs.json
 *
 * The rows are courier-jobs-rows.json's.
 */

use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Redis;
use Illuminate\Support\Facades\Route;

const PATHS = ['send', 'route', 'sort', 'drop', 'later', 'nested', 'undo', 'stop', 'reject/plain'];

if ($argc === 1) {
    // An app for each server: Laravel keeps its connections.
    $cases = [];
    foreach (['up', 'undefined', 'down'] as $server) {
        $out = [];
        exec(implode(' ', array_map(escapeshellarg(...), [PHP_BINARY, ...($ini = getenv('REDIS_EXTENSION')) ? ['-d', 'extension='.$ini] : [], __FILE__, $server])), $out, $code);
        if ($code !== 0) {
            fwrite(STDERR, implode("\n", $out)."\n");
            exit(1);
        }
        $cases = [...$cases, ...json_decode(implode("\n", $out), true, flags: JSON_THROW_ON_ERROR)];
    }
    echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
    exit;
}

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Models', 'Jobs', 'Services', 'Http/Controllers'] as $dir) {
    foreach (glob(__DIR__.'/courier-app/app/app/'.$dir.'/*.php') as $file) {
        require $file;
    }
}
$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config([
    'database.default' => 'courier',
    'database.connections.courier' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => ''],
    'queue' => (require __DIR__.'/courier-app/app/config/queue.php') + ['failed' => ['driver' => 'database-uuids', 'database' => 'courier', 'table' => 'failed_jobs']],
    'queue.default' => 'redis',
    'cache.default' => 'array',
    'logging.default' => 'null',
]);
[, $server] = $argv;
if ($server === 'undefined') {
    config(['queue.connections.redis.connection' => 'nowhere']);
} elseif ($server === 'down') {
    config(['database.redis.default.port' => '1']);
}
$setup = json_decode(file_get_contents(__DIR__.'/courier-jobs-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ([...$setup['create'], ...$setup['php']] as $sql) {
    DB::statement($sql);
}
Route::middleware('api')->prefix('api')->group(__DIR__.'/courier-app/app/routes/api.php');
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$cases = [];
foreach (PATHS as $path) {
    foreach ($setup['reset'] as $sql) {
        DB::statement($sql);
    }
    if ($server === 'up') {
        Redis::connection()->flushdb();
    }
    $path = '/api/parcels/1/'.$path;
    $request = Illuminate\Http\Request::create($path, 'POST', server: ['HTTP_ACCEPT' => 'application/json']);
    $response = $kernel->handle($request);
    $kernel->terminate($request, $response);
    $case = ['server' => $server, 'path' => $path, 'status' => $response->getStatusCode(), 'body' => $response->getContent()];
    $case['rows'] = DB::scalar($setup['parcels']).' / '.DB::scalar($setup['marks']);
    if ($server === 'up') {
        $case['sent'] = 'default:'.Redis::connection()->llen('queues:default').';slow:'.Redis::connection()->llen('queues:slow');
        Artisan::call('queue:work', ['--stop-when-empty' => true, '--sleep' => 0, '--queue' => 'default,slow']);
        $case['done'] = DB::scalar($setup['parcels']).' / '.DB::scalar($setup['marks']);
        $case['failed'] = DB::scalar($setup['failed']);
    }
    $cases[] = $case;
}

echo json_encode($cases, JSON_THROW_ON_ERROR);
