<?php

declare(strict_types=1);

/*
 * Writes courier-jobs-guzzle-7.json and courier-jobs-guzzle-8.json, each from an app with that
 * version of Guzzle: what Laravel answers the courier-app fixture's controller, whose
 * actions send queued jobs, and the rows each request and its jobs leave, on the `sync` queue and
 * on the `database` queue with a worker after the request. Run it from a Laravel app's directory
 * (one with vendor/), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/courier-jobs.php > crates/cognate-gen/tests/fixtures/courier-jobs-guzzle-8.json
 *
 * The tests of the generated courier-app (crates/cognate-go-gen/tests/courier-tests) read the
 * cases, over the rows of courier-jobs-rows.json before each one.
 */

use App\Http\Controllers\ParcelController;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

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
    'cache.default' => 'array',
    'logging.default' => 'null',
]);
$setup = json_decode(file_get_contents(__DIR__.'/courier-jobs-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ([...$setup['create'], ...$setup['php']] as $sql) {
    DB::statement($sql);
}
Route::middleware('api')->prefix('api')->group(__DIR__.'/courier-app/app/routes/api.php');
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$socket = stream_socket_server('tcp://127.0.0.1:0');
$server = stream_socket_get_name($socket, false);
fclose($socket);
$partner = proc_open(
    [PHP_BINARY, '-S', $server, __DIR__.'/courier-partner.php'],
    [['file', '/dev/null', 'r'], ['file', '/dev/null', 'w'], ['file', '/dev/null', 'w']],
    $pipes,
);
register_shutdown_function(fn () => proc_terminate($partner));
for ($i = 0; $i < 100 && ! ($up = @stream_socket_client('tcp://'.$server)); $i++) {
    usleep(50_000);
}
if (! $up) {
    fwrite(STDERR, "The partner's server didn't start.\n");
    exit(1);
}
fclose($up);

$cases = [];
foreach (['sync', 'database'] as $queue) {
    config(['queue.default' => $queue]);
    foreach ($setup['paths'] as $path) {
        foreach ($setup['reset'] as $sql) {
            DB::statement(str_replace('{server}', $server, $sql));
        }
        $request = Illuminate\Http\Request::create($path, 'POST', server: ['HTTP_ACCEPT' => 'application/json']);
        $response = $kernel->handle($request);
        $kernel->terminate($request, $response);
        $case = ['queue' => $queue, 'path' => $path, 'status' => $response->getStatusCode(), 'body' => $response->getContent()];
        if ($queue === 'database') {
            $case['sent'] = DB::scalar($setup['jobs']);
            Artisan::call('queue:work', ['--stop-when-empty' => true, '--sleep' => 0]);
        }
        $case += ['parcels' => DB::scalar($setup['parcels']), 'marks' => DB::scalar($setup['marks']), 'left' => DB::scalar($setup['jobs']), 'failed' => DB::scalar($setup['failed'])];
        $cases[] = $case;
    }
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
