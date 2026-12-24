<?php

declare(strict_types=1);

/*
 * Writes typed-reads.json: what Laravel answers the routes-app fixture's `HamperController`, which
 * writes a row before it reads the last validated value, and how many rows each request
 * leaves. Run it from a Laravel app's directory (one with vendor/), with APP_DEBUG=false and
 * APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/typed-reads.php > crates/cognate-gen/tests/fixtures/typed-reads.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests). The tables
 * are empty before each case.
 */

use App\Http\Controllers\HamperController;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Enums/ParcelState', 'Models/Band', 'Models/Barge', 'Models/Hamper', 'Models/Parcel', 'Models/Port', 'Models/Skill', 'Http/Controllers/HamperController'] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'reads', 'database.connections.reads' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
DB::statement('CREATE TABLE barges (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)');
DB::statement('CREATE TABLE hampers (id INTEGER PRIMARY KEY, barge_id INTEGER NOT NULL, tons INTEGER NOT NULL, created_at DATETIME, updated_at DATETIME)');
DB::statement('CREATE TABLE parcels (id INTEGER PRIMARY KEY, depot_id INTEGER, state VARCHAR NOT NULL, grams INTEGER NOT NULL, created_at DATETIME, updated_at DATETIME, deleted_at DATETIME)');
DB::statement('CREATE TABLE bands (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, formed_on DATE, created_at DATETIME, updated_at DATETIME)');
DB::statement('CREATE TABLE band_skill (band_id INTEGER NOT NULL, skill_id INTEGER NOT NULL)');
DB::statement('CREATE TABLE ports (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL)');
Route::middleware('api')->controller(HamperController::class)->group(function () {
    Route::post('api/hampers', 'store');
    Route::post('api/hampers/weigh', 'weigh');
    Route::post('api/hampers/ship', 'ship');
    Route::post('api/hampers/crew', 'crew');
    Route::post('api/hampers/book', 'book');
    Route::post('api/hampers/seal', 'seal');
    Route::post('api/hampers/pack', 'pack');
    Route::post('api/hampers/recheck', 'recheck');
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

const FORM = 'application/x-www-form-urlencoded';
const JSON = 'application/json';
const TABLES = ['barges', 'hampers', 'parcels', 'bands', 'band_skill', 'ports'];
$cases = [];
foreach ([
    ['/api/hampers', FORM, 'name=oak&tons=7'],
    ['/api/hampers', FORM, 'name=oak&tons=%2B7'],
    ['/api/hampers', FORM, 'name=oak&tons=x'],
    ['/api/hampers', FORM, 'name=oak'],
    ['/api/hampers', JSON, '{"name":"oak","tons":7}'],
    ['/api/hampers', JSON, '{"name":"oak","tons":-0}'],
    ['/api/hampers', JSON, '{"name":"oak","tons":7.0}'],
    ['/api/hampers', JSON, '{"name":"oak","tons":true}'],
    ['/api/hampers/weigh', FORM, 'name=elm&tons=8'],
    ['/api/hampers/weigh', FORM, 'name=elm&tons=8&heavy=1'],
    ['/api/hampers/weigh', FORM, 'name=elm&tons=%2B8'],
    ['/api/hampers/weigh', FORM, 'name=elm&tons=%2B8&heavy=1'],
    ['/api/hampers/weigh', FORM, 'name=elm&heavy=1'],
    ['/api/hampers/ship', FORM, 'name=ash&depot=5&state=packed'],
    ['/api/hampers/ship', FORM, 'name=ash&depot=05&state=packed'],
    ['/api/hampers/ship', FORM, 'name=ash&depot=5&state=nope'],
    ['/api/hampers/crew', JSON, '{"name":"fir","skills":[1,2]}'],
    ['/api/hampers/crew', JSON, '{"name":"fir","skills":["3"]}'],
    ['/api/hampers/crew', JSON, '{"name":"fir","skills":["+3"]}'],
    ['/api/hampers/crew', JSON, '{"name":"fir","skills":[1,2.5]}'],
    ['/api/hampers/book', FORM, 'name=yew&at=2026-02-03+04:05:06'],
    ['/api/hampers/book', FORM, 'name=yew&at=next+friday'],
    ['/api/hampers/seal', FORM, 'name=box&word='.str_repeat('w', 72)],
    ['/api/hampers/seal', FORM, 'name=box&word='.str_repeat('w', 73)],
    ['/api/hampers/pack', FORM, 'name=bay&tons=7'],
    ['/api/hampers/recheck', FORM, 'name=gum&tons=7'],
] as [$path, $type, $sent]) {
    foreach (TABLES as $table) {
        DB::table($table)->delete();
    }
    $fields = [];
    if ($type === FORM) {
        parse_str($sent, $fields);
    }
    $request = Illuminate\Http\Request::create($path, 'POST', $fields, server: ['HTTP_ACCEPT' => JSON, 'CONTENT_TYPE' => $type], content: $sent);
    $response = $kernel->handle($request);
    $kernel->terminate($request, $response);
    $cases[] = ['path' => $path, 'type' => $type, 'sent' => $sent, 'status' => $response->getStatusCode(), 'body' => $response->getContent(), 'rows' => array_map(fn (string $table): int => DB::table($table)->count(), TABLES)];
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
