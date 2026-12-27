<?php

declare(strict_types=1);

/*
 * Writes named-connections.json: what Laravel answers the routes-app fixture's `LogbookController`,
 * whose actions read, make and write models of the `reporting` connection while another one is the
 * default, and the rows each request leaves in both databases. Run it from a Laravel app's directory
 * (one with vendor/), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/named-connections.php > crates/cognate-gen/tests/fixtures/named-connections.json
 *
 * The tests of the generated routes-app read them on both targets (crates/cognate-gen/tests/app-tests,
 * crates/cognate-go-gen/tests/app-tests), over the rows of named-connections-rows.json before each case.
 */

use App\Http\Controllers\LogbookController;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Models/Twin', 'Models/Logbook', 'Http/Controllers/LogbookController'] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
$memory = ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => ''];
config(['database.default' => 'app', 'database.connections.app' => $memory, 'database.connections.reporting' => $memory]);
$setup = json_decode(file_get_contents(__DIR__.'/named-connections-rows.json'), true, flags: JSON_THROW_ON_ERROR);
$places = ['app', 'reporting'];
foreach ($places as $place) {
    DB::connection($place)->statement($setup['create']);
}
Route::middleware('api')->controller(LogbookController::class)->group(function () {
    foreach (['open', 'reopen', 'keep', 'renew', 'make', 'show', 'sink', 'deepen', 'change', 'lower', 'drop', 'reread', 'each', 'write', 'add', 'erase'] as $action) {
        Route::post('api/logbook/'.$action, $action);
    }
    Route::get('api/logbook/list', 'list');
    Route::get('api/logbook/read/{id}', 'read');
    Route::get('api/logbook/count', 'count');
    Route::get('api/logbook/above/{id}', 'above');
    Route::get('api/logbook/below/{id}', 'below');
    Route::get('api/logbook/pairs', 'pairs');
    Route::get('api/logbook/beside/{id}', 'beside');
    Route::get('api/logbook/apart/{id}', 'apart');
    Route::get('api/logbook/keyed/{id}', 'keyed');
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

// `north` is a row of both databases, `south` of the reporting one, `east` of the app's own.
$sent = [];
foreach (['open', 'reopen', 'keep', 'renew', 'make', 'show', 'sink', 'deepen', 'change', 'lower', 'drop', 'reread', 'write', 'add', 'erase'] as $action) {
    foreach (['north', 'south', 'east', 'new'] as $name) {
        // A second row of the name breaks the unique index: an error page of its own.
        if (! in_array($action, ['make', 'add'], true) || in_array($name, ['east', 'new'], true)) {
            $sent[] = ['POST', '/api/logbook/'.$action, "{\"name\":\"$name\"}"];
        }
    }
}
$sent[] = ['POST', '/api/logbook/each', '{}'];
foreach (['list', 'count', 'read/1', 'read/2', 'read/9', 'above/1', 'above/2', 'above/9', 'below/1', 'below/2', 'pairs', 'beside/1', 'beside/2', 'beside/9', 'apart/1', 'apart/4', 'apart/9', 'keyed/1', 'keyed/2', 'keyed/4'] as $path) {
    $sent[] = ['GET', '/api/logbook/'.$path, ''];
}
$cases = [];
foreach ($sent as [$method, $path, $body]) {
    $rows = [];
    foreach ($places as $place) {
        foreach ($setup['reset'][$place] as $sql) {
            DB::connection($place)->statement($sql);
        }
    }
    $request = Illuminate\Http\Request::create($path, $method, server: ['HTTP_ACCEPT' => 'application/json', 'CONTENT_TYPE' => 'application/json'], content: $body);
    $response = $kernel->handle($request);
    $kernel->terminate($request, $response);
    foreach ($places as $place) {
        $rows[$place] = DB::connection($place)->scalar($setup['rows']);
    }
    $cases[] = ['method' => $method, 'path' => $path, 'sent' => $body, 'status' => $response->getStatusCode(), 'body' => $response->getContent(), 'rows' => $rows];
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
