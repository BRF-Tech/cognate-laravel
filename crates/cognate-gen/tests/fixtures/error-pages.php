<?php

declare(strict_types=1);

/*
 * Writes error-pages.json: the pages Laravel answers a browser with where the routes-app fixture's
 * `StopController` stops, where no route matches and where a form has no token. The app overrides no
 * error view. Run it from a Laravel 13 app's directory (one with vendor/), with APP_ENV=production,
 * APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/error-pages.php > crates/cognate-gen/tests/fixtures/error-pages.json
 *
 * Laravel 12's pages have other class names in their markup. The tests of the generated routes-app
 * read the file on both targets (crates/cognate-gen/tests/app-tests,
 * crates/cognate-go-gen/tests/app-tests).
 */

use App\Http\Controllers\StopController;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
require __DIR__.'/routes-app/app/app/Http/Controllers/StopController.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['session.driver' => 'array']);
Route::middleware('web')->controller(StopController::class)->group(function () {
    Route::get('stops/{why}', 'stop');
    Route::post('stops', 'store');
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$cases = [];
foreach (['GET stops/refused', 'GET stops/refused-why', 'GET stops/gone', 'GET stops/stale', 'GET stops/broken', 'GET stops/open', 'POST stops', 'GET no-such-stop'] as $asked) {
    [$method, $path] = explode(' ', $asked);
    $request = Illuminate\Http\Request::create('/'.$path, $method, server: ['HTTP_ACCEPT' => 'text/html']);
    $response = $kernel->handle($request);
    $cases[] = [
        'method' => $method,
        'path' => '/'.$path,
        'status' => $response->getStatusCode(),
        'content_type' => $response->headers->get('Content-Type'),
        'cache_control' => $response->headers->get('Cache-Control'),
        'body' => $response->getContent(),
    ];
    $kernel->terminate($request, $response);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
