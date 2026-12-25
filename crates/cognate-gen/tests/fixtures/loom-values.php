<?php

declare(strict_types=1);

/*
 * Writes loom-values.json: what Laravel answers the routes-app fixture's `LoomController` (language
 * lines whose key the request gives, as text, as JSON and in a view), the rows each request leaves, and
 * the exception behind a 500 (`raised`: its class and its message, without the view's path). Run it from a
 * Laravel app's directory (one with vendor/), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/loom-values.php > crates/cognate-gen/tests/fixtures/loom-values.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests), over the rows
 * of skein-values-rows.json before each case.
 */

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Facade;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
$fixture = __DIR__.'/routes-app/app/';
require $fixture.'app/Models/Skein.php';
require $fixture.'app/Http/Controllers/LoomController.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config([
    'app.locale' => 'en',
    'app.fallback_locale' => 'en',
    'view.paths' => [$fixture.'resources/views'],
    'database.default' => 'skeins',
    'database.connections.skeins' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => ''],
]);
$app->useLangPath($fixture.'lang');
foreach (['translator', 'translation.loader', 'view', 'view.finder'] as $made) {
    $app->forgetInstance($made);
}
Facade::clearResolvedInstances();
$setup = json_decode(file_get_contents(__DIR__.'/skein-values-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($setup['create'] as $sql) {
    DB::statement($sql);
}

// The fixture's own route lines.
$routes = file_get_contents($fixture.'routes/plain.php');
eval(substr($routes, strpos($routes, 'Route::middleware(\'api\')->controller(\App\Http\Controllers\LoomController::class)')));
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$cases = [];
$ask = function (string $action, array $sent) use (&$cases, $kernel, $setup): void {
    foreach ($setup['reset'] as $sql) {
        DB::statement($sql);
    }
    $path = "/api/looms/$action";
    $sent = json_encode($sent, JSON_THROW_ON_ERROR);
    $request = Illuminate\Http\Request::create($path, 'POST', server: ['HTTP_ACCEPT' => 'application/json', 'CONTENT_TYPE' => 'application/json'], content: $sent);
    $response = $kernel->handle($request);
    $kernel->terminate($request, $response);
    $raised = $response->exception ?? null;
    $cases[] = [
        'path' => $path,
        'sent' => $sent,
        'status' => $response->getStatusCode(),
        'type' => $response->headers->get('Content-Type'),
        'body' => $response->getContent(),
        'rows' => DB::scalar($setup['rows']),
        'raised' => $raised === null ? null : [$raised::class, preg_replace('/ \(View: .*\)$/', '', $raised->getMessage())],
    ];
};

// A line, a line of its own characters, one with counts, groups, an empty one, a number, a missing one.
$words = ['one', 'amp', 'count', 'pair', 'list', 'pair.deep', 'pair.left', 'none', 'size', 'gone & <b>', ''];
foreach (range(1, 7) as $kind) {
    foreach ($words as $word) {
        $ask('text', ['kind' => $kind, 'word' => $word]);
    }
}
foreach (['store', 'late', 'loud', 'line'] as $action) {
    foreach ($words as $word) {
        $ask($action, ['word' => $word]);
    }
    $ask($action, ['word' => ['pair']]);
}
foreach (range(1, 9) as $kind) {
    foreach ($words as $word) {
        $ask('page', ['kind' => $kind, 'word' => $word]);
    }
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
