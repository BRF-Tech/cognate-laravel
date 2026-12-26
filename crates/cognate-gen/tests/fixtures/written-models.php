<?php

declare(strict_types=1);

/*
 * Writes written-models.json: what Laravel answers the routes-app fixture's `SatchelController`,
 * whose actions return the model a create() or an update() wrote and which leaves a column or a
 * relation out of its JSON (`$hidden`, `$visible`), and the rows each request leaves. Run it from a
 * Laravel app's directory (one with vendor/), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/written-models.php > crates/cognate-gen/tests/fixtures/written-models.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests), over the rows
 * of written-models-rows.json before each case.
 */

use App\Http\Controllers\SatchelController;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Models/Depot', 'Models/Satchel', 'Models/Pannier', 'Http/Resources/SatchelTagResource', 'Http/Controllers/SatchelController'] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'written', 'database.connections.written' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
$setup = json_decode(file_get_contents(__DIR__.'/written-models-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($setup['create'] as $sql) {
    DB::statement($sql);
}
Route::middleware('api')->controller(SatchelController::class)->group(function () {
    Route::post('api/satchels', 'store');
    Route::post('api/satchels/open', 'open');
    Route::post('api/satchels/wear', 'wear');
    Route::put('api/satchels/{satchel}', 'change');
    Route::put('api/panniers/{pannier}', 'swap');
    Route::post('api/satchels/send', 'send');
    Route::post('api/satchels/carry', 'carry');
    Route::put('api/panniers/{pannier}/strap', 'strap');
    Route::post('api/satchels/tag', 'tag');
    Route::put('api/satchels/{satchel}/tag', 'retag');
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

const FORM = 'application/x-www-form-urlencoded';
const JSON = 'application/json';
$cases = [];
foreach ([
    ['POST', '/api/satchels'],
    ['POST', '/api/satchels/open'],
    ['POST', '/api/satchels/wear'],
    ['PUT', '/api/satchels/1'],
    ['PUT', '/api/panniers/1'],
    ['POST', '/api/satchels/send'],
    ['POST', '/api/satchels/carry'],
    ['PUT', '/api/panniers/1/strap'],
    ['POST', '/api/satchels/tag'],
    ['PUT', '/api/satchels/1/tag'],
] as [$method, $path]) {
    foreach ([
        [FORM, 'label=new&note=n&clasp=steel&depot_id=1'],
        [FORM, 'label=new&clasp=steel&depot_id=1'],
        [FORM, 'label=new&note=&clasp=steel'],
        [FORM, 'clasp=steel'],
        [JSON, '{"label":"new","note":"n","clasp":"steel","depot_id":1}'],
        [JSON, '{"label":"new","note":null,"clasp":"steel","depot_id":null}'],
        [JSON, '{"clasp":"steel","label":"new"}'],
        // Whole numbers sent as text, and what isn't one.
        [JSON, '{"label":"new","clasp":"steel","depot_id":"1"}'],
        [JSON, '{"label":"new","clasp":"steel","depot_id":"-7"}'],
        [JSON, '{"label":"new","clasp":"steel","depot_id":" 1 "}'],
        [JSON, '{"label":"new","clasp":"steel","depot_id":""}'],
        [JSON, '{"label":"new","clasp":"steel","depot_id":"+1"}'],
        [JSON, '{"label":"new","clasp":"steel","depot_id":"-0"}'],
        [JSON, '{"label":"new","clasp":"steel","depot_id":"01"}'],
        [JSON, '{"label":"new","clasp":"steel","depot_id":"1.0"}'],
        [JSON, '{"label":"new","clasp":"steel","depot_id":"1e3"}'],
        [JSON, '{"label":"new","clasp":"steel","depot_id":"99999999999999999999"}'],
    ] as [$type, $sent]) {
        foreach ($setup['reset'] as $sql) {
            DB::statement($sql);
        }
        $fields = [];
        if ($type === FORM) {
            parse_str($sent, $fields);
        }
        $request = Illuminate\Http\Request::create($path, $method, $fields, server: ['HTTP_ACCEPT' => JSON, 'CONTENT_TYPE' => $type], content: $sent);
        $response = $kernel->handle($request);
        $kernel->terminate($request, $response);
        $cases[] = ['method' => $method, 'path' => $path, 'type' => $type, 'sent' => $sent, 'status' => $response->getStatusCode(), 'body' => $response->getContent(), 'rows' => DB::scalar($setup['rows'])];
    }
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
