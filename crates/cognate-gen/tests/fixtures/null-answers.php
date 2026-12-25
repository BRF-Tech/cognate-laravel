<?php

declare(strict_types=1);

/*
 * Writes null-answers.json: what Laravel answers the routes-app fixture's `LocketController`, whose
 * actions give a null to `response()->json()`, to `response()` and to the router, and read columns
 * with a cast through pluck() and toArray(). Run it from a Laravel app's directory (one with
 * vendor/), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/null-answers.php > crates/cognate-gen/tests/fixtures/null-answers.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests), over each set
 * of rows of null-answers-rows.json.
 */

use App\Http\Controllers\LocketController;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Enums/ParcelState', 'Models/Locket', 'Http/Controllers/LocketController'] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'lockets', 'database.connections.lockets' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
$setup = json_decode(file_get_contents(__DIR__.'/null-answers-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($setup['create'] as $sql) {
    DB::statement($sql);
}
$facts = json_decode(file_get_contents(__DIR__.'/routes-app/php-facts.json'), true, flags: JSON_THROW_ON_ERROR);
$paths = [];
foreach ($facts['laravel']['routes'] as $route) {
    [$class, $action] = explode('@', $route['action']) + [1 => ''];
    if ($class === LocketController::class) {
        Route::middleware('api')->get($route['uri'], [$class, $action]);
        array_push($paths, ...($action === 'found' ? [$route['uri'], $route['uri'].'?id=9'] : [$route['uri']]));
    }
}
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$cases = [];
foreach ($setup['sets'] as $rows => $set) {
    foreach ($set as $sql) {
        DB::statement($sql);
    }
    foreach ($paths as $path) {
        $request = Illuminate\Http\Request::create('/'.$path, 'GET', server: ['HTTP_ACCEPT' => 'application/json']);
        $response = $kernel->handle($request);
        $kernel->terminate($request, $response);
        $cases[] = ['rows' => $rows, 'path' => '/'.$path, 'status' => $response->getStatusCode(), 'type' => $response->headers->get('Content-Type'), 'body' => $response->getContent()];
    }
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
