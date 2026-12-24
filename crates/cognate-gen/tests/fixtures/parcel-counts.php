<?php

declare(strict_types=1);

/*
 * Writes parcel-counts.json: what Laravel answers the routes-app fixture's `ParcelCountController`,
 * whose handlers count the rows of queries, relations, local scopes and collections. Run it from a
 * Laravel app's directory (one with vendor/), with APP_DEBUG=false and APP_KEY set, on SQLite or on
 * an empty PostgreSQL database:
 *
 *   php crates/cognate-gen/tests/fixtures/parcel-counts.php [<host> <port> <user> <database>] > crates/cognate-gen/tests/fixtures/parcel-counts.json
 *
 * Laravel 12 and 13 write the same cases on both. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests).
 */

use App\Http\Controllers\ParcelCountController;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Enums/ParcelState', 'Models/Depot', 'Models/Parcel', 'Http/Controllers/ParcelCountController'] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'parcels', 'database.connections.parcels' => isset($argv[4])
    ? ['driver' => 'pgsql', 'host' => $argv[1], 'port' => $argv[2], 'username' => $argv[3], 'password' => '', 'database' => $argv[4], 'charset' => 'utf8', 'prefix' => '', 'search_path' => 'public']
    : ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
$setup = json_decode(file_get_contents(__DIR__.'/parcel-counts-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($setup as $sql) {
    DB::statement($sql);
}
Route::middleware('api')->controller(ParcelCountController::class)->group(function () {
    Route::get('api/counts', 'all');
    Route::get('api/counts/scoped', 'scoped');
    Route::get('api/counts/listed', 'listed');
    Route::get('api/counts/chosen', 'chosen');
    Route::get('api/counts/depots/{depot}', 'depot');
    Route::get('api/counts/depots/{depot}/loaded', 'loaded');
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$cases = [];
foreach ([
    'api/counts', 'api/counts/scoped', 'api/counts/listed',
    'api/counts/chosen', 'api/counts/chosen?above=1', 'api/counts/chosen?above=1000',
    'api/counts/depots/1', 'api/counts/depots/2', 'api/counts/depots/9',
    'api/counts/depots/1/loaded', 'api/counts/depots/2/loaded',
] as $path) {
    $request = Illuminate\Http\Request::create('/'.$path, 'GET', server: ['HTTP_ACCEPT' => 'application/json']);
    $response = $kernel->handle($request);
    $cases[] = ['path' => '/'.$path, 'status' => $response->getStatusCode(), 'body' => $response->getContent()];
    $kernel->terminate($request, $response);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
