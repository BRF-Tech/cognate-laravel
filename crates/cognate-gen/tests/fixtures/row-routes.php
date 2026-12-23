<?php

declare(strict_types=1);

/*
 * Writes row-routes.json: what Laravel answers the routes-app fixture's `ChestController`, whose
 * rules ask for a row (`exists`, `unique`, but for the row at hand), an enum's value and a list's items.
 * Each request finds the same rows. Run it from a Laravel app's directory (one with vendor/), with
 * APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/row-routes.php > crates/cognate-gen/tests/fixtures/row-routes.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests).
 */

use App\Http\Controllers\ChestController;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\Facades\Schema;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Models/Barge', 'Models/Chest', 'Enums/Rig', 'Http/Controllers/ChestController'] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'order', 'database.connections.order' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
foreach (['barges', 'chests'] as $table) {
    Schema::create($table, function ($t) {
        $t->id();
        $t->string('name');
        $t->timestamps();
    });
}
DB::table('barges')->insert([['id' => 1, 'name' => 'rope'], ['id' => 7, 'name' => 'sealed']]);
DB::table('chests')->insert([['id' => 1, 'name' => 'tin'], ['id' => 2, 'name' => 'oak']]);
Route::middleware('api')->group(function () {
    Route::post('api/chests', [ChestController::class, 'store']);
    Route::put('api/chests/{chest}', [ChestController::class, 'update']);
    Route::put('api/chests/{chest}/move', [ChestController::class, 'move']);
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$cases = [];
foreach ([
    ['POST', 'api/chests', '{"name":"elm","barge_id":1}'],
    ['POST', 'api/chests', '{"name":"elm","barge_id":"7","rig":"sloop","barges":[1,"7"]}'],
    ['POST', 'api/chests', '{"name":"tin","barge_id":1}'],
    ['POST', 'api/chests', '{"name":" tin ","barge_id":9,"rig":"brig"}'],
    ['POST', 'api/chests', '{"name":"Tin","barge_id":null,"rig":null}'],
    ['POST', 'api/chests', '{"name":7,"barge_id":"x","rig":["sloop"]}'],
    ['POST', 'api/chests', '{"name":"elm","barge_id":1,"barges":[]}'],
    ['POST', 'api/chests', '{"name":"elm","barge_id":1,"barges":[1,9,"x",7]}'],
    ['POST', 'api/chests', '{"name":"elm","barge_id":1,"barges":"1"}'],
    ['POST', 'api/chests', '{"name":"elm","barge_id":1,"barges":{"a":1,"b":9}}'],
    ['POST', 'api/chests', '{"name":"elm","barge_id":1,"barges":[[1],7]}'],
    ['POST', 'api/chests', '{"name":"elm","barge_id":1,"barges":[null,7]}'],
    ['POST', 'api/chests', '{}'],
    ['PUT', 'api/chests/1', '{"name":"tin"}'],
    ['PUT', 'api/chests/1', '{"name":"oak"}'],
    ['PUT', 'api/chests/1', '{"name":"elm"}'],
    ['PUT', 'api/chests/2', '{"name":"tin"}'],
    ['PUT', 'api/chests/9', '{"name":"tin"}'],
    ['PUT', 'api/chests/1/move', '{"name":"tin","barge":7}'],
    ['PUT', 'api/chests/2/move', '{"name":"tin","barge":7}'],
    ['PUT', 'api/chests/1/move', '{"name":"elm","barge":"8"}'],
    ['PUT', 'api/chests/9/move', '{"name":"elm","barge":7}'],
] as [$method, $path, $body]) {
    $request = Illuminate\Http\Request::create('/'.$path, $method, server: [
        'CONTENT_TYPE' => 'application/json',
        'HTTP_ACCEPT' => 'application/json',
    ], content: $body);
    $response = $kernel->handle($request);
    $cases[] = ['method' => $method, 'path' => '/'.$path, 'sent' => $body, 'status' => $response->getStatusCode(), 'body' => $response->getContent()];
    $kernel->terminate($request, $response);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
