<?php

declare(strict_types=1);

/*
 * Writes observed-writes.json: what Laravel answers the routes-app fixture's `BuoyController`, whose
 * actions find or create a model with observers, and the rows each request leaves: the observers'
 * order, one that throws, one whose own write breaks a unique index, a row another request writes
 * between the look and the insert, each in a transaction and outside one. Run it from a Laravel
 * app's directory (one with vendor/), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/observed-writes.php > crates/cognate-gen/tests/fixtures/observed-writes.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests), over the rows
 * of observed-writes-rows.json before each case.
 */

use App\Http\Controllers\BuoyController;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach ([
    'Models/Anchor', 'Models/Barge', 'Models/Logline', 'Models/Twin', 'Models/Buoy', 'Models/Marker', 'Models/Slip',
    'Observers/BuoyObserver', 'Observers/MarkerObserver', 'Observers/SlipObserver', 'Http/Controllers/BuoyController',
] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'observed', 'database.connections.observed' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
$setup = json_decode(file_get_contents(__DIR__.'/observed-writes-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($setup['create'] as $sql) {
    DB::statement($sql);
}
Route::middleware('api')->controller(BuoyController::class)->group(function () {
    Route::post('api/buoys', 'store');
    Route::post('api/buoys/inside', 'inside');
    Route::post('api/buoys/caught', 'caught');
    Route::post('api/buoys/moor', 'moor');
    Route::post('api/buoys/sound', 'sound');
    Route::post('api/markers', 'mark');
    Route::post('api/slips', 'slip');
    Route::get('api/buoys/chart', 'chart');
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

const FORM = 'application/x-www-form-urlencoded';
const JSON = 'application/json';
$sent = [['GET', '/api/buoys/chart', FORM, '']];
foreach (['new', 'north', 'sunk', 'raced', 'cursed', 'twice'] as $name) {
    $sent[] = ['POST', '/api/buoys', FORM, "name=$name&depth=7"];
    $sent[] = ['POST', '/api/buoys', JSON, "{\"name\":\"$name\",\"depth\":7}"];
    foreach (['inside', 'caught', 'moor'] as $path) {
        $sent[] = ['POST', '/api/buoys/'.$path, JSON, "{\"name\":\"$name\"}"];
    }
    $sent[] = ['POST', '/api/buoys/sound', FORM, "name=$name&depth=3"];
    $sent[] = ['POST', '/api/buoys/sound', JSON, "{\"name\":\"$name\",\"depth\":9}"];
}
foreach (['markers', 'slips'] as $path) {
    foreach (['open', 'shut'] as $name) {
        $sent[] = ['POST', '/api/'.$path, JSON, "{\"name\":\"$name\"}"];
    }
}
$cases = [];
foreach ($sent as [$method, $path, $type, $body]) {
    foreach ($setup['reset'] as $sql) {
        DB::statement($sql);
    }
    $fields = [];
    if ($type === FORM) {
        parse_str($body, $fields);
    }
    $request = Illuminate\Http\Request::create($path, $method, $fields, server: ['HTTP_ACCEPT' => JSON, 'CONTENT_TYPE' => $type], content: $body);
    $response = $kernel->handle($request);
    $kernel->terminate($request, $response);
    $cases[] = ['method' => $method, 'path' => $path, 'type' => $type, 'sent' => $body, 'status' => $response->getStatusCode(), 'body' => $response->getContent(), 'rows' => DB::scalar($setup['rows'])];
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
