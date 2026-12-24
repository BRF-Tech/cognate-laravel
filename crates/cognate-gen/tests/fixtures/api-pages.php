<?php

declare(strict_types=1);

/*
 * Writes api-pages.json: what Laravel answers the routes-app fixture's `BookPageController`, whose
 * handlers answer with a page of models. Run it from a Laravel app's directory (one with vendor/), with
 * APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/api-pages.php > crates/cognate-gen/tests/fixtures/api-pages.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests).
 */

use App\Http\Controllers\BookPageController;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Enums/Stock', 'Enums/Binding', 'Enums/Wear', 'Models/Room', 'Models/Shelf', 'Models/Book', 'Http/Resources/RoomResource', 'Http/Resources/ShelfResource', 'Http/Resources/BookResource', 'Http/Controllers/BookPageController'] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'shelves', 'database.connections.shelves' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
$setup = json_decode(file_get_contents(__DIR__.'/api-resources-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($setup as $sql) {
    DB::statement($sql);
}
Route::middleware('api')->controller(BookPageController::class)->group(function () {
    Route::get('api/pages/books', 'books');
    Route::get('api/pages/own', 'own');
    Route::get('api/pages/shelves/{shelf}', 'json');
    Route::get('api/pages/kept', 'kept');
    Route::get('api/pages/simple', 'simple');
    Route::get('api/pages/rest', 'rest');
    Route::get('api/pages/found', 'found');
    Route::get('api/pages/like', 'like');
    Route::get('api/pages/counted', 'counted');
    Route::get('api/pages/busy', 'busy');
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

// Enough rows for every shape of the links' window.
foreach (range(4, 30) as $id) {
    DB::table('books')->insert(['id' => $id, 'shelf_id' => $id % 2 ? 1 : null, 'title' => 'Book '.$id, 'pages' => 200]);
}

$cases = [];
foreach ([
    'api/pages/books', 'api/pages/books?page=2', 'api/pages/books?page=9', 'api/pages/books?per_page=4&page=3',
    'api/pages/books?per_page=0', 'api/pages/books?per_page=100', 'api/pages/books?per_page=1&page=15',
    'api/pages/books?page=0', 'api/pages/books?page=-1', 'api/pages/books?page=x', 'api/pages/books?page=02', 'api/pages/books?page=%2B2', 'api/pages/books?page=2.0',
    'api/pages/own', 'api/pages/own?page=15', 'api/pages/own?page=8', 'api/pages/own?page=9', 'api/pages/own?page=7',
    'api/pages/shelves/1', 'api/pages/shelves/2', 'api/pages/shelves/9',
    'api/pages/shelves/1?b=2&a=%20x%20&page=2&c=&d=%C3%A9%2F~+z', 'api/pages/shelves/1?q=1&q=2',
    'api/pages/kept?sort=name&page=12', 'api/pages/kept?page=27', 'api/pages/kept?page=5',
    'api/pages/simple', 'api/pages/simple?page=2&a=1', 'api/pages/simple?page=4', 'api/pages/simple?page=5',
    'api/pages/rest', 'api/pages/rest?page=2', 'api/pages/rest?per_page=30',
    'api/pages/found', 'api/pages/found?search=book', 'api/pages/found?search=BOOK+2&page=2', 'api/pages/found?search=0', 'api/pages/found?search=',
    'api/pages/found?search=%25', 'api/pages/found?search=k__0', 'api/pages/found?search=%5C', 'api/pages/found?search=%27%22', 'api/pages/found?search=%C3%89',
    'api/pages/found?shelf=1&page=3', 'api/pages/found?shelf=1&search=3', 'api/pages/found?shelf=0', 'api/pages/found?over=199&page=2', 'api/pages/found?over=0', 'api/pages/found?over=250',
    'api/pages/found?loose=1', 'api/pages/found?loose=0&search=1', 'api/pages/found?loose=&search=2&shelf=2',
    'api/pages/like', 'api/pages/like?pattern=book+1_', 'api/pages/like?pattern=0', 'api/pages/like?pattern=Book+7', 'api/pages/like?pattern=',
    'api/pages/counted', 'api/pages/counted?page=2', 'api/pages/counted?page=3', 'api/pages/busy', 'api/pages/busy?page=2',
] as $path) {
    $request = Illuminate\Http\Request::create('/'.$path, 'GET', server: ['HTTP_ACCEPT' => 'application/json']);
    $response = $kernel->handle($request);
    $cases[] = ['path' => '/'.$path, 'status' => $response->getStatusCode(), 'body' => $response->getContent()];
    $kernel->terminate($request, $response);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
