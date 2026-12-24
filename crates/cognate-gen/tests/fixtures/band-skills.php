<?php

declare(strict_types=1);

/*
 * Writes band-skills.json: what Laravel answers the routes-app fixture's `BandController`, whose
 * handlers write a many-to-many relation's join table, and the rows after each request. Run it from
 * a Laravel app's directory (one with vendor/), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/band-skills.php > crates/cognate-gen/tests/fixtures/band-skills.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests). The request's
 * own time is written as `now`; `rowid` shows which rows stayed as they were.
 */

use App\Http\Controllers\BandController;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Models/Band', 'Models/Skill', 'Http/Controllers/BandController'] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'bands', 'database.connections.bands' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '', 'foreign_key_constraints' => true]]);
$setup = json_decode(file_get_contents(__DIR__.'/band-skills-rows.json'), true, flags: JSON_THROW_ON_ERROR);
$reads = json_decode(file_get_contents(__DIR__.'/band-skills-reads.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($setup as $sql) {
    DB::statement($sql);
}
Route::middleware('api')->controller(BandController::class)->group(function () {
    Route::get('api/bands', 'index');
    Route::put('api/bands/{band}/skills', 'sync');
    Route::put('api/bands/{band}/given', 'given');
    Route::delete('api/bands/{band}/skills', 'clear');
    Route::patch('api/bands/{band}/keep', 'keep');
    Route::patch('api/bands/{band}/toggle', 'toggle');
    Route::post('api/bands/{band}/skills/{skill}', 'attach');
    Route::post('api/bands/{band}/skills', 'add');
    Route::delete('api/bands/{band}/skills/{skill}', 'detach');
    Route::patch('api/bands/{band}/leave', 'leave');
    Route::delete('api/bands/{band}/all', 'none');
    Route::put('api/bands/{band}/together', 'together');
    Route::put('api/bands/{band}/trainings', 'train');
    Route::get('api/bands/{band}/day', 'day');
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$cases = [];
foreach ([
    ['GET', 'api/bands', null],
    ['GET', 'api/bands/1/day', null],
    ['GET', 'api/bands/2/day', null],
    ['PUT', 'api/bands/1/skills', '{"skills":[1,3]}'],
    ['PUT', 'api/bands/1/skills', '{"skills":["3","3",3,"1"]}'],
    ['PUT', 'api/bands/1/skills', '{"skills":[]}'],
    ['PUT', 'api/bands/1/skills', '{}'],
    ['PUT', 'api/bands/1/skills', '{"skills":{"a":4,"b":2}}'],
    ['PUT', 'api/bands/1/skills', '{"skills":[2,99,1]}'],
    ['PUT', 'api/bands/9/skills', '{"skills":[1]}'],
    ['PUT', 'api/bands/1/given', '{"skills":[1,2]}'],
    ['PUT', 'api/bands/1/given', '{"skills":3}'],
    ['PUT', 'api/bands/1/given', '{"skills":"2"}'],
    ['PUT', 'api/bands/1/given', '{"skills":null}'],
    ['PUT', 'api/bands/1/given', '{"skills":[4]}'],
    ['PUT', 'api/bands/1/given', '{}'],
    ['PATCH', 'api/bands/1/keep', '{"skills":[2]}'],
    ['PATCH', 'api/bands/1/keep', '{"skills":[1,2]}'],
    ['PATCH', 'api/bands/1/keep', '{"skills":[]}'],
    ['PATCH', 'api/bands/1/keep', '{}'],
    ['PATCH', 'api/bands/1/toggle', '{"skills":[1,3,"4",3]}'],
    ['PATCH', 'api/bands/1/toggle', '{"skills":[]}'],
    ['DELETE', 'api/bands/1/skills/2', null],
    ['DELETE', 'api/bands/1/skills/2', null],
    ['POST', 'api/bands/1/skills/2', null],
    ['POST', 'api/bands/1/skills/2', null],
    ['POST', 'api/bands/1/skills/9', null],
    ['POST', 'api/bands/2/skills', '{"skills":[2,"3"]}'],
    ['POST', 'api/bands/2/skills', '{"skills":[4,4]}'],
    ['POST', 'api/bands/2/skills', '{"skills":[4,99]}'],
    ['POST', 'api/bands/2/skills', '{"skills":[]}'],
    ['POST', 'api/bands/2/skills', '{}'],
    ['PATCH', 'api/bands/2/leave', '{"skills":[2,2,99]}'],
    ['PATCH', 'api/bands/2/leave', '{"skills":[]}'],
    ['PATCH', 'api/bands/2/leave', '{"skills":3}'],
    ['PUT', 'api/bands/2/together', '{"skills":[4,99]}'],
    ['GET', 'api/bands', null],
    ['PUT', 'api/bands/2/together', '{"skills":[4,1]}'],
    ['PUT', 'api/bands/1/trainings', '{"skills":[2,3]}'],
    ['PUT', 'api/bands/1/trainings', '{"skills":["2"]}'],
    ['DELETE', 'api/bands/1/skills', null],
    ['DELETE', 'api/bands/2/all', null],
    ['DELETE', 'api/bands/2/all', null],
    ['GET', 'api/bands', null],
    // What sync() detached keeps the keys it had among the linked ids: none, from the start, from the
    // middle, from the end, apart, all.
    ['PUT', 'api/bands/1/skills', '{"skills":[1,2,3,4]}'],
    ['PUT', 'api/bands/1/skills', '{"skills":[4,3,2,1]}'],
    ['PUT', 'api/bands/1/skills', '{"skills":[2,3,4]}'],
    ['PUT', 'api/bands/1/skills', '{"skills":[4,2]}'],
    ['PUT', 'api/bands/1/skills', '{"skills":[1,2,3,4]}'],
    ['GET', 'api/bands', null],
    ['PUT', 'api/bands/1/skills', '{"skills":[2,3]}'],
    ['PUT', 'api/bands/1/skills', '{"skills":[2]}'],
    ['PUT', 'api/bands/1/skills', '{"skills":[3,4]}'],
    ['PUT', 'api/bands/1/trainings', '{"skills":[1,2,3]}'],
    ['PUT', 'api/bands/1/trainings', '{"skills":[1,3]}'],
    // toggle() gives its detached ids as a list.
    ['PATCH', 'api/bands/1/toggle', '{"skills":[4]}'],
    ['PATCH', 'api/bands/1/toggle', '{"skills":[1,2,3]}'],
    ['PATCH', 'api/bands/1/toggle', '{"skills":[2,4]}'],
    ['PATCH', 'api/bands/1/toggle', '{"skills":[1,4]}'],
    ['PATCH', 'api/bands/1/toggle', '{"skills":3}'],
    ['PATCH', 'api/bands/1/toggle', '{"skills":null}'],
    ['PATCH', 'api/bands/1/keep', '{"skills":null}'],
    ['PATCH', 'api/bands/1/leave', '{"skills":"2"}'],
    ['PATCH', 'api/bands/1/leave', '{}'],
    ['GET', 'api/bands', null],
] as [$method, $path, $body]) {
    $request = Illuminate\Http\Request::create('/'.$path, $method, server: [
        'CONTENT_TYPE' => 'application/json',
        'HTTP_ACCEPT' => 'application/json',
    ], content: $body ?? '');
    Carbon::setTestNow('2020-02-02 02:02:02');
    $response = $kernel->handle($request);
    $answer = str_replace('2020-02-02T02:02:02.000000Z', 'now', $response->getContent());
    $rows = array_map(fn (string $sql) => str_replace('2020-02-02 02:02:02', 'now', current((array) DB::selectOne($sql))), $reads);
    $cases[] = ['method' => $method, 'path' => '/'.$path, 'sent' => $body, 'status' => $response->getStatusCode(), 'body' => $answer, 'rows' => $rows];
    $kernel->terminate($request, $response);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
