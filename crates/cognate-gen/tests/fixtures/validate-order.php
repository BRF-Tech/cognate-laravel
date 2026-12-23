<?php

declare(strict_types=1);

/*
 * Writes validate-order.json: what Laravel answers the routes-app fixture's `BargeController`, whose
 * handlers take a bound model and validate the request: a missing row, an input the rules refuse, and
 * both. Run it from a Laravel app's directory (one with vendor/), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/validate-order.php > crates/cognate-gen/tests/fixtures/validate-order.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests).
 */

use App\Http\Controllers\BargeController;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\Facades\Schema;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Models/Barge', 'Models/Chest', 'Enums/Rig', 'Http/Requests/BargeLoadRequest', 'Http/Controllers/BargeController'] as $class) {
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
DB::table('barges')->insert([['id' => 1, 'name' => 'rope'], ['id' => 2, 'name' => 'sealed']]);
DB::table('chests')->insert(['id' => 1, 'name' => 'tin']);
Route::middleware('api')->group(function () {
    Route::patch('api/barges/{barge}', [BargeController::class, 'rename']);
    Route::patch('api/barges/{barge}/chests/{chest}', [BargeController::class, 'move']);
    Route::patch('api/barges/{barge}/tons/{tons}', [BargeController::class, 'weigh']);
    Route::patch('api/barges/{barge}/seal', [BargeController::class, 'seal']);
    Route::patch('api/barges/{barge}/rig/{rig}', [BargeController::class, 'rig']);
    Route::patch('api/barges/{barge}/load', [BargeController::class, 'load']);
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$good = '{"name":"j"}';
// Refused for a missing field, not for a value's type: these cases are about the order alone.
$bad = '{"note":"j"}';
$broken = '{"name":';
$cases = [];
foreach ([
    ['api/barges/1', $good], ['api/barges/1', $bad], ['api/barges/1', $broken],
    ['api/barges/9', $good], ['api/barges/9', $bad], ['api/barges/9', $broken],
    ['api/barges/1/chests/1', $good], ['api/barges/1/chests/1', $bad],
    ['api/barges/1/chests/8', $bad], ['api/barges/9/chests/1', $bad], ['api/barges/9/chests/8', $bad],
    ['api/barges/1/tons/5', $good], ['api/barges/1/tons/5', $bad],
    ['api/barges/1/tons/x', $bad], ['api/barges/9/tons/5', $bad], ['api/barges/9/tons/x', $bad],
    ['api/barges/1/seal', '{"name":"j","open":true}'], ['api/barges/1/seal', '{"note":"j","open":true}'],
    ['api/barges/1/seal', $bad], ['api/barges/2/seal', $bad], ['api/barges/9/seal', $bad],
    ['api/barges/1/rig/sloop', $good], ['api/barges/1/rig/sloop', $bad], ['api/barges/1/rig/brig', $bad],
    ['api/barges/9/rig/sloop', $bad], ['api/barges/9/rig/brig', $bad],
    ['api/barges/1/load', $good], ['api/barges/1/load', $bad], ['api/barges/1/load', '{"note":"j","crew":"none"}'],
    ['api/barges/9/load', $good], ['api/barges/9/load', $bad], ['api/barges/9/load', '{"note":"j","crew":"none"}'],
] as [$path, $body]) {
    $request = Illuminate\Http\Request::create('/'.$path, 'PATCH', server: [
        'CONTENT_TYPE' => 'application/json',
        'HTTP_ACCEPT' => 'application/json',
    ], content: $body);
    $response = $kernel->handle($request);
    $cases[] = ['path' => '/'.$path, 'sent' => $body, 'status' => $response->getStatusCode(), 'body' => $response->getContent()];
    $kernel->terminate($request, $response);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
