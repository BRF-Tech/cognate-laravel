<?php

declare(strict_types=1);

/*
 * Writes parcel-forms-sqlite.json and parcel-forms-pgsql.json: what Laravel answers the routes-app
 * fixture's `ParcelFormController`, whose form requests give text to an integer column and to a
 * column with an enum cast, and the row each one leaves. Run it from a Laravel app's directory (one
 * with vendor/), with APP_DEBUG=false and APP_KEY set, on SQLite or on an empty PostgreSQL database:
 *
 *   php crates/cognate-gen/tests/fixtures/parcel-forms.php [<host> <port> <user> <database>] > crates/cognate-gen/tests/fixtures/parcel-forms-sqlite.json
 *
 * Laravel 12 and 13 write the same cases. The tests of the generated routes-app read them on both
 * targets (crates/cognate-gen/tests/app-tests, crates/cognate-go-gen/tests/app-tests). The rows are
 * those of parcel-forms-rows.json before each case; a row's own times are written as `now`.
 */

use App\Http\Controllers\ParcelFormController;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

$root = getcwd();
require $root.'/vendor/autoload.php';
foreach (['Enums/ParcelState', 'Models/Parcel', 'Http/Requests/ParcelStoreRequest', 'Http/Requests/ParcelChangeRequest', 'Http/Controllers/ParcelFormController'] as $class) {
    require __DIR__.'/routes-app/app/app/'.$class.'.php';
}

$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'forms', 'database.connections.forms' => isset($argv[4])
    ? ['driver' => 'pgsql', 'host' => $argv[1], 'port' => $argv[2], 'username' => $argv[3], 'password' => '', 'database' => $argv[4], 'charset' => 'utf8', 'prefix' => '', 'search_path' => 'public']
    : ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
$setup = json_decode(file_get_contents(__DIR__.'/parcel-forms-rows.json'), true, flags: JSON_THROW_ON_ERROR)[isset($argv[4]) ? 'pgsql' : 'sqlite'];
foreach ($setup['create'] as $sql) {
    DB::statement($sql);
}
Route::middleware('api')->controller(ParcelFormController::class)->group(function () {
    Route::post('api/parcels', 'store');
    Route::put('api/parcels/{parcel}', 'change');
    Route::post('api/parcels/open', 'open');
    Route::get('api/parcels/{parcel}', 'show');
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);

const FORM = 'application/x-www-form-urlencoded';
const JSON = 'application/json';
$form = fn (array $with) => [FORM, http_build_query(array_filter([...['depot_id' => '1', 'state' => 'packed', 'grams' => '90'], ...$with], fn ($v) => $v !== null))];
$json = fn (array $with) => [JSON, json_encode([...['depot_id' => 1, 'state' => 'packed', 'grams' => 90], ...$with], JSON_PRESERVE_ZERO_FRACTION)];
$sent = [$form([]), $json([]), $form(['depot_id' => '2', 'state' => 'on the way', 'grams' => '7', 'note' => 'x']), $form(['grams' => '40']), $form(['crew' => 'none'])];
foreach (['2', ' 2', '2 ', '+2', '02', '2.0', '2e0', '9', '-1', 'abc', '2abc', ''] as $text) {
    $sent[] = $form(['depot_id' => $text]);
    $sent[] = $json(['depot_id' => $text]);
}
$sent[] = $form(['depot_id' => null]);
foreach ([2, 9, 2.0, 2.5, true, null, []] as $value) {
    $sent[] = $json(['depot_id' => $value]);
}
foreach (['received', ' received ', 'Received', 'lost', ''] as $text) {
    $sent[] = $form(['state' => $text]);
    $sent[] = $json(['state' => $text]);
}
$sent[] = $form(['state' => null]);
foreach ([1, true, null, ['packed']] as $value) {
    $sent[] = $json(['state' => $value]);
}

$cases = [];
$ask = function (string $method, string $path, ?string $type, ?string $body) use ($kernel): array {
    $server = ['HTTP_ACCEPT' => 'application/json'] + ($type === null ? [] : ['CONTENT_TYPE' => $type]);
    $fields = [];
    if ($type === FORM) {
        parse_str($body, $fields);
    }
    $request = Illuminate\Http\Request::create('/'.$path, $method, $fields, server: $server, content: $body ?? '');
    $response = $kernel->handle($request);
    $kernel->terminate($request, $response);

    return ['status' => $response->getStatusCode(), 'body' => str_replace('2020-02-02T02:02:02.000000Z', 'now', $response->getContent())];
};
$case = function (string $method, string $path, ?string $type, ?string $body, string $row) use (&$cases, $ask, $setup): void {
    foreach ($setup['reset'] as $sql) {
        DB::statement($sql);
    }
    Carbon::setTestNow('2020-02-02 02:02:02');
    $answer = $ask($method, $path, $type, $body);
    $cases[] = ['method' => $method, 'path' => '/'.$path, 'type' => $type, 'sent' => $body, ...$answer, 'row' => '/'.$row, 'then' => $ask('GET', $row, null, null)];
};
foreach ($sent as [$type, $body]) {
    $case('POST', 'api/parcels', $type, $body, 'api/parcels/3');
    $case('PUT', 'api/parcels/1', $type, $body, 'api/parcels/1');
}
$case('POST', 'api/parcels/open', null, null, 'api/parcels/3');

echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
