<?php

declare(strict_types=1);

/*
 * Writes sail-pages.json: the pages Laravel answers for the routes-app fixture's `SailController`,
 * whose views call methods of their model, and are of the app's own view namespace, and its
 * `LanternController`, whose handlers only pass on a page. Run it from a
 * Laravel app's directory (one with vendor/), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/sail-pages.php > crates/cognate-gen/tests/fixtures/sail-pages.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests).
 */

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\Facades\View;

$root = getcwd();
require $root.'/vendor/autoload.php';
$fixture = __DIR__.'/routes-app/app/';
foreach (['Barge', 'Anchor', 'Port', 'Crew'] as $model) {
    require $fixture.'app/Models/'.$model.'.php';
}
require $fixture.'app/Http/Controllers/SailController.php';
require $fixture.'app/Http/Controllers/LanternController.php';
require $fixture.'app/Providers/DockServiceProvider.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config([
    'app.locale' => 'en',
    'app.url' => 'http://localhost',
    'session.driver' => 'array',
    'view.paths' => [$fixture.'resources/views'],
    'database.default' => 'order',
    'database.connections.order' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => ''],
]);
$app->setLocale('en');
$app->forgetInstance('view');
$app->forgetInstance('view.finder');
View::clearResolvedInstances();
$app->register(App\Providers\DockServiceProvider::class);
foreach (json_decode(file_get_contents(__DIR__.'/sail-pages-rows.json'), true, flags: JSON_THROW_ON_ERROR) as $sql) {
    DB::statement($sql);
}

// The fixture's own route lines.
$routes = file_get_contents($fixture.'routes/plain.php');
eval(substr($routes, strpos($routes, 'Route::middleware(\'web\')->controller(\App\Http\Controllers\SailController::class)')));
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$paths = ['/lanterns/a%26b', '/lanterns/a%26b/lit'];
foreach (['card', 'sides', 'crew', 'dates', 'branch', 'flag', 'bow', 'dock', 'moment', 'listed'] as $page) {
    array_push($paths, "/sails/7/$page", "/sails/8/$page");
}
$cases = [];
foreach ($paths as $path) {
    $request = Illuminate\Http\Request::create('http://localhost'.$path, server: ['HTTP_ACCEPT' => 'text/html']);
    $response = $kernel->handle($request);
    // Laravel's own error page differs by its release: its status is what counts here.
    $cases[] = ['path' => $path, 'status' => $response->getStatusCode()]
        + ($response->getStatusCode() === 200 ? ['body' => $response->getContent()] : []);
    $kernel->terminate($request, $response);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
