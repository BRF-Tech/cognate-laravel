<?php

declare(strict_types=1);

/*
 * Writes ledger-pages.json: the pages Laravel answers for the routes-app fixture's `LedgerController`,
 * whose views use anonymous components, slots, `route()` with parameters, `@error` and `old()`. The
 * requests are one visitor's: each sends the cookies of the answers before it. Run it from a Laravel
 * app's directory (one with vendor/), with APP_DEBUG=false and APP_KEY set:
 *
 *   php crates/cognate-gen/tests/fixtures/ledger-pages.php > crates/cognate-gen/tests/fixtures/ledger-pages.json
 *
 * Laravel 12 and 13 write the same cases but one: the tags of a build whose imports import others, which
 * Laravel follows since 13.8.0. `ledger-pages.php same` leaves that case out, and `ledger-pages.php assets`,
 * run with Laravel 12, writes it alone: ledger-assets-flat.json. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests).
 */

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\Facades\Schema;

$root = getcwd();
require $root.'/vendor/autoload.php';
$fixture = __DIR__.'/routes-app/app/';
require $fixture.'app/Models/Barge.php';
require $fixture.'app/Models/Anchor.php';
require $fixture.'app/Models/Port.php';
require $fixture.'app/Models/Crew.php';
require $fixture.'app/Models/Badge.php';
require $fixture.'app/Http/Controllers/LedgerController.php';

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config([
    'app.name' => 'Ledgers & co',
    'app.url' => 'http://localhost',
    'session.driver' => 'array',
    'view.paths' => [$fixture.'resources/views'],
    'database.default' => 'order',
    'database.connections.order' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => ''],
]);
$app->forgetInstance('view');
$app->forgetInstance('view.finder');
Illuminate\Support\Facades\View::clearResolvedInstances();
Schema::create('barges', function ($t) {
    $t->id();
    $t->string('name');
    $t->timestamps();
});
Schema::create('anchors', function ($t) {
    $t->id();
    $t->integer('barge_id');
    $t->string('name');
});
Schema::create('ports', function ($t) {
    $t->id();
    $t->string('name');
});
Schema::create('barge_port', function ($t) {
    $t->integer('barge_id');
    $t->integer('port_id');
});
DB::table('ports')->insert([['id' => 1, 'name' => 'Oslo'], ['id' => 2, 'name' => 'Bergen']]);
DB::table('barge_port')->insert([['barge_id' => 7, 'port_id' => 2], ['barge_id' => 7, 'port_id' => 1]]);
DB::table('barges')->insert([['id' => 7, 'name' => "seal'ed", 'created_at' => '2024-03-02 21:05:09']]);
DB::table('barges')->insert([['id' => 8, 'name' => 'bare', 'created_at' => '2024-03-02 21:05:09']]);
DB::table('anchors')->insert([
    ['id' => 1, 'barge_id' => 7, 'name' => 'bow'],
    ['id' => 2, 'barge_id' => 7, 'name' => 'stern & "spare"'],
    ['id' => 3, 'barge_id' => 7, 'name' => 'kedge'],
]);

foreach ([
    "CREATE TABLE crews (id INTEGER PRIMARY KEY, barge_id INTEGER NOT NULL, name VARCHAR NOT NULL, deleted_at DATETIME)",
    "CREATE TABLE badges (id INTEGER PRIMARY KEY, crew_id INTEGER, giver_id INTEGER NOT NULL)",
    "INSERT INTO crews (id, barge_id, name, deleted_at) WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 31) SELECT i, 7 + i % 2, 'hand ' || i, CASE WHEN i IN (3, 31) THEN '2024-03-02 21:05:09' END FROM n",
    "INSERT INTO badges (id, crew_id, giver_id) VALUES (1, 1, 1), (2, 3, 1), (3, NULL, 3)",
] as $sql) {
    DB::statement($sql);
}

// The fixture's own route lines, from the comment on.
$routes = file_get_contents($fixture.'routes/plain.php');
$from = strpos($routes, "Route::middleware('web')->group(");
eval('use App\Http\Controllers\LedgerController; use Illuminate\Support\Facades\Route; '.substr($routes, $from));
Route::getRoutes()->refreshNameLookups();
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$cases = [];
$cookies = [];
// The app's public directory, as each of the last requests finds it.
$public = sys_get_temp_dir().'/ledger-public-'.getmypid();
$app->usePublicPath($public);
// Laravel's own Vite, without the attributes the installed Livewire gives its tags: the fixture has none.
$app->forgetInstance(Illuminate\Foundation\Vite::class);
Illuminate\Support\Facades\Vite::clearResolvedInstance(Illuminate\Foundation\Vite::class);
$manifest = json_encode([
    '_shared-Ba1.js' => ['file' => 'assets/shared-Ba1.js', 'name' => 'shared', 'css' => ['assets/shared-Cs2.css'], 'imports' => ['_deep-De3.js']],
    '_deep-De3.js' => ['file' => 'assets/deep-De3.js', 'name' => 'deep', 'imports' => ['_shared-Ba1.js']],
    'resources/css/app.css' => ['file' => 'assets/app-Dq4.css', 'src' => 'resources/css/app.css', 'isEntry' => true, 'integrity' => 'sha384-abc'],
    'resources/js/app.js' => ['file' => 'assets/app-Ef5.js', 'name' => 'app', 'src' => 'resources/js/app.js', 'isEntry' => true, 'imports' => ['_shared-Ba1.js'], 'css' => ['assets/app-Gh6.css']],
    'resources/js/chart.js' => ['file' => 'assets/chart-Ij7.js', 'name' => 'chart', 'src' => 'resources/js/chart.js', 'isEntry' => true, 'imports' => ['_deep-De3.js']],
], JSON_UNESCAPED_SLASHES);
foreach ([
    ['GET', '/ledger/7', ''],
    ['GET', '/ledger-barges/7', ''],
    ['GET', '/ledger-fleet', ''],
    ['GET', '/ledger-anchors', ''],
    ['GET', '/ledger-barges/7/anchors', ''],
    ['GET', '/ledger-form?tab=a%3Cb+c', ''],
    ['GET', '/ledger-form?tab=%3C/script%3E%22%27%26%E2%80%A8', ''],
    ['POST', '/ledger', 'name=&kind=sideways'],
    ['GET', '/ledger-form', ''],
    ['GET', '/ledger-form', ''],
    ['POST', '/ledger', 'name=%3Ctoo+long%3E&kind=out'],
    ['GET', '/ledger-form', ''],
    ['POST', '/ledger', 'name=tin&kind=out'],
    ['GET', '/ledger-form', ''],
    ['GET', '/ledger-barges/7/loaded', ''],
    ['GET', '/ledger-barges/7/json', ''],
    ['GET', '/ledger-barges/7/when', ''],
    ['GET', '/ledger-assets', '', []],
    ['GET', '/ledger-assets', '', ['hot' => "http://[::1]:5173\n", 'build/manifest.json' => $manifest]],
    ['GET', '/ledger-assets', '', ['build/manifest.json' => $manifest]],
    ['GET', '/ledger-barges/7/anchors', '', ['build/manifest.json' => $manifest]],
    ['GET', '/ledger-crews', ''],
    ['GET', '/ledger-crews?tab=a+%3Cb%3E&page=8&none=', ''],
    ['GET', '/ledger-crews?page=14', ''],
    ['GET', '/ledger-crews?page=29', ''],
    ['GET', '/ledger-crews?page=99', ''],
    ['GET', '/ledger-crews/short', ''],
    ['GET', '/ledger-crews/short?page=3&tab=a', ''],
    ['GET', '/ledger-crews/short?page=9', ''],
    ['GET', '/ledger-barges/8/crews', ''],
    ['GET', '/ledger-badges', ''],
    ['GET', '/ledger-counted', ''],
    ['GET', '/ledger-givers', ''],
] as $sent) {
    $build = $sent[1] === '/ledger-assets' && array_keys($sent[3]) === ['build/manifest.json'];
    if (match ($argv[1] ?? '') { 'same' => $build, 'assets' => ! $build, default => false }) {
        continue;
    }
    [$method, $path, $form] = $sent;
    $files = $sent[3] ?? [];
    foreach (['hot', 'build/manifest.json'] as $name) {
        @unlink($public.'/'.$name);
    }
    foreach ($files as $name => $text) {
        @mkdir(dirname($public.'/'.$name), recursive: true);
        file_put_contents($public.'/'.$name, $text);
    }
    parse_str($form, $fields);
    $request = Illuminate\Http\Request::create('http://localhost'.$path, $method, $fields, $cookies, server: [
        'HTTP_ACCEPT' => 'text/html',
        'HTTP_REFERER' => 'http://localhost/ledger-form',
        'HTTP_SEC_FETCH_SITE' => 'same-origin',
    ] + ($method === 'POST' ? ['CONTENT_TYPE' => 'application/x-www-form-urlencoded'] : []));
    $response = $kernel->handle($request);
    foreach ($response->headers->getCookies() as $cookie) {
        $cookies[$cookie->getName()] = $cookie->getValue();
    }
    $case = ['method' => $method, 'path' => $path, 'form' => $form, 'public' => (object) $files, 'status' => $response->getStatusCode()];
    // A redirect's own page isn't compared, only where it goes.
    $cases[] = $case + ($response->isRedirection()
        ? ['location' => $response->headers->get('Location')]
        // Laravel's own error page differs by its release: its status is what counts here.
        : ($response->getStatusCode() === 500 ? [] : ['body' => $response->getContent()]));
    $kernel->terminate($request, $response);
}

foreach (['/build/manifest.json', '/build', ''] as $name) {
    is_dir($public.$name) ? rmdir($public.$name) : @unlink($public.$name);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
