<?php

declare(strict_types=1);

/*
 * Writes api-resources.json: what Laravel answers the routes-app fixture's `ShelfController`, whose
 * handlers return API resources. Run it from a Laravel app's directory (one with vendor/), with
 * APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/api-resources.php > crates/cognate-gen/tests/fixtures/api-resources.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests). A row's own
 * times are the request's, so they are written as `now`.
 */

use App\Http\Controllers\BookIntakeController;
use App\Http\Controllers\ShelfController;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Enums/Binding', 'Enums/Wear', 'Models/Room', 'Models/Shelf', 'Models/Book', 'Http/Resources/RoomResource', 'Http/Resources/ShelfResource', 'Http/Resources/BookResource', 'Http/Controllers/ShelfController', 'Enums/Stock', 'Http/Resources/BookIntakeResource', 'Http/Requests/BookShelveRequest', 'Http/Controllers/BookIntakeController'] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'shelves', 'database.connections.shelves' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
$setup = json_decode(file_get_contents(__DIR__.'/api-resources-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($setup as $sql) {
    DB::statement($sql);
}
Route::middleware('api')->controller(ShelfController::class)->group(function () {
    Route::get('api/shelves', 'index');
    Route::post('api/shelves', 'store');
    Route::get('api/books', 'books');
    Route::get('api/shelves/{shelf}', 'show');
    Route::patch('api/shelves/{shelf}', 'rename');
    Route::get('api/shelves/{shelf}/full', 'full');
    Route::get('api/shelves/{shelf}/loaded', 'loaded');
    Route::get('api/shelves/{shelf}/inside', 'inside');
    Route::get('api/shelves/{shelf}/more', 'more');
    Route::get('api/shelves/{shelf}/accepted', 'accepted');
    Route::get('api/rooms/{room}', 'room');
});
Route::middleware('api')->controller(BookIntakeController::class)->group(function () {
    Route::post('api/books', 'store');
    foreach (['plain', 'branch', 'bound', 'given', 'page'] as $case) {
        Route::post('api/books/'.$case, $case);
    }
    Route::patch('api/books/{book}', 'change');
    Route::post('api/shelves/{shelf}/books', 'shelve');
    Route::patch('api/books/{book}/refile', 'refile');
});
app('view')->addLocation(__DIR__.'/routes-app/app/resources/views');
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);
// Reads of a column a create wasn't given: the generated handlers answer 501.
$refused = ['api/books/plain', 'api/books/branch', 'api/books/bound', 'api/books/page'];

$cases = [];
foreach ([
    ['GET', 'api/shelves', null], ['GET', 'api/books', null],
    ['GET', 'api/shelves/1', null], ['GET', 'api/shelves/2', null], ['GET', 'api/shelves/9', null],
    ['GET', 'api/shelves/1/full', null], ['GET', 'api/shelves/2/full', null],
    ['GET', 'api/shelves/1/loaded', null], ['GET', 'api/shelves/2/loaded', null],
    ['GET', 'api/shelves/1/inside', null], ['GET', 'api/shelves/1/more', null], ['GET', 'api/shelves/1/accepted', null],
    ['GET', 'api/rooms/1', null],
    ['POST', 'api/shelves', '{"name":"top"}'], ['POST', 'api/shelves', '{}'],
    ['PATCH', 'api/shelves/1', '{"name":"low"}'],
    ['GET', 'api/shelves', null],
    ['POST', 'api/shelves/1/books', '{"title":"Eddy","pages":4,"other":1}'], ['POST', 'api/shelves/2/books', '{"title":"Gale","pages":5,"note":"new"}'],
    ['POST', 'api/shelves/1/books', '{"title":"Eddy","pages":4,"note":null}'], ['POST', 'api/shelves/1/books', '{"note":"new"}'],
    ['POST', 'api/shelves/1/books', '{"title":"Eddy","pages":4,"crew":"none"}'], ['POST', 'api/shelves/9/books', '{"title":"Eddy","pages":4}'],
    ['PATCH', 'api/books/4', '{}'], ['PATCH', 'api/books/5', '{}'],
    ['PATCH', 'api/books/4/refile', '{"title":"Foam","pages":6,"note":"x","copies":9}'], ['PATCH', 'api/books/4/refile', '{"title":"Foam"}'],
    ['GET', 'api/books', null],
    ['POST', 'api/books', null], ['POST', 'api/books/plain', null], ['POST', 'api/books/branch', null],
    ['POST', 'api/books/bound', null], ['POST', 'api/books/given', null], ['POST', 'api/books/page', null],
    ['PATCH', 'api/books/1', '{}'], ['PATCH', 'api/books/1', '{"title":"Tide"}'], ['PATCH', 'api/books/1', '{"pages":5}'],
    ['PATCH', 'api/books/1', '{"shelf_id":null}'], ['PATCH', 'api/books/1', '{"title":"Ebb","pages":7,"shelf_id":2}'],
    ['PATCH', 'api/books/1', '{"title":""}'], ['PATCH', 'api/books/1', '{"title":null}'], ['PATCH', 'api/books/1', '{"title":"0123456789"}'],
    ['PATCH', 'api/books/1', '{"pages":null}'], ['PATCH', 'api/books/1', '{"pages":"x","other":1}'], ['PATCH', 'api/books/99', '{}'],
] as [$method, $path, $body]) {
    $request = Illuminate\Http\Request::create('/'.$path, $method, server: [
        'CONTENT_TYPE' => 'application/json',
        'HTTP_ACCEPT' => 'application/json',
    ], content: $body ?? '');
    Carbon::setTestNow('2020-02-02 02:02:02');
    $response = $kernel->handle($request);
    $answer = str_replace('2020-02-02T02:02:02.000000Z', 'now', $response->getContent());
    $cases[] = ['method' => $method, 'path' => '/'.$path, 'sent' => $body, 'status' => $response->getStatusCode(), 'body' => $answer, 'refused' => in_array($path, $refused, true)];
    $kernel->terminate($request, $response);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
