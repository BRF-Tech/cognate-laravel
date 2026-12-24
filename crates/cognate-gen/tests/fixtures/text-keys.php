<?php

declare(strict_types=1);

/*
 * Writes text-keys-sqlite.json and text-keys-pgsql.json: what Laravel answers the routes-app
 * fixture's `TextKeyController`, whose queries compare text with an integer column. PHP binds the
 * text and the database reads it, so the two databases answer differently. Run it from a Laravel
 * app's directory (one with vendor/), with APP_DEBUG=false and APP_KEY set, on SQLite or on an empty
 * PostgreSQL database:
 *
 *   php crates/cognate-gen/tests/fixtures/text-keys.php [<host> <port> <user> <database>] > crates/cognate-gen/tests/fixtures/text-keys-sqlite.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests).
 */

use App\Http\Controllers\TextKeyController;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Enums/Stock', 'Models/Book', 'Http/Controllers/TextKeyController'] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'keys', 'database.connections.keys' => isset($argv[4])
    ? ['driver' => 'pgsql', 'host' => $argv[1], 'port' => $argv[2], 'username' => $argv[3], 'password' => '', 'database' => $argv[4], 'charset' => 'utf8', 'prefix' => '', 'search_path' => 'public']
    : ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
$setup = json_decode(file_get_contents(__DIR__.'/text-keys-rows.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($setup as $sql) {
    DB::statement($sql);
}
Route::middleware('api')->controller(TextKeyController::class)->group(function () {
    foreach (['same', 'shelf', 'other', 'below', 'either', 'found', 'sure'] as $way) {
        Route::get('api/keys/'.$way.'/{text}', $way);
    }
    Route::get('api/keys/asked', 'asked');
    Route::get('api/keys/asked-shelf', 'askedShelf');
    Route::get('api/keys/asked-found', 'askedFound');
    Route::get('api/keys/listed', 'listed');
    Route::get('api/keys/maybe', 'maybe');
    Route::get('api/keys/bound/{book}', 'bound');
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

$texts = ['1', 'abc', '1abc', ' 1', '1 ', "\t1", "\u{a0}1", '+1', '-1', '01', '1.0', '1.', '1.5', '.5', '1e1', '1E0', '0x1', '1_0', '0', '-0', '99999999999999999999', '9223372036854775807', '9223372036854775808', 'null', 'true', "1'"];
$paths = [];
foreach (['same', 'shelf', 'other', 'below', 'either', 'found', 'sure'] as $way) {
    foreach ($texts as $text) {
        $paths[] = 'api/keys/'.$way.'/'.rawurlencode($text);
    }
}
foreach (['asked', 'asked-shelf', 'asked-found', 'maybe'] as $way) {
    $paths[] = 'api/keys/'.$way;
    foreach (['', ...$texts] as $text) {
        $paths[] = 'api/keys/'.$way.'?id='.rawurlencode($text);
    }
}
$paths[] = 'api/keys/listed';
foreach (['', ...$texts] as $text) {
    $paths[] = 'api/keys/listed?ids[]='.rawurlencode($text).'&ids[]=2';
}
foreach ($texts as $text) {
    $paths[] = 'api/keys/bound/'.rawurlencode($text);
}

$cases = [];
foreach ($paths as $path) {
    $request = Illuminate\Http\Request::create('/'.$path, 'GET', server: ['HTTP_ACCEPT' => 'application/json']);
    $response = $kernel->handle($request);
    $cases[] = ['path' => '/'.$path, 'status' => $response->getStatusCode(), 'body' => $response->getContent()];
    $kernel->terminate($request, $response);
}

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
