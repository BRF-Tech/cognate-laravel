<?php

declare(strict_types=1);

/*
 * Laravel's answers to rules.json: `$request->validate()` of each set's rules, messages and names, with
 * each of its bodies as a JSON request. A case is [body, answer], indexes into the file's lists, and
 * [body, answer, Laravel 12's] where the two majors differ. From a Laravel app's directory:
 *
 *   APP_KEY=.. php <repo>/crates/cognate-gen/tests/fixtures/rules.php <rules.json> > <out>
 *
 * `recorded` is when: a few texts name a time of that day (`now`, a zone's letter).
 * The tests run the generated validators of both targets on the same file.
 */
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\Facades\Schema;

$root = getcwd();
require $root.'/vendor/autoload.php';
$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config(['database.default' => 'rules', 'database.connections.rules' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
Schema::create('barges', function ($t) {
    $t->id();
    $t->string('name');
});
DB::table('barges')->insert([['id' => 1, 'name' => 'rope'], ['id' => 7, 'name' => 'tin']]);

$set = null;
Route::middleware('api')->post('/rules', function (Request $request) use (&$set) {
    return response()->json($request->validate($set['rules'], $set['messages'] ?? [], $set['attributes'] ?? []));
});
$kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);
$in = json_decode(file_get_contents($argv[1]), true, 512, JSON_THROW_ON_ERROR);
$answers = [];
$sets = [];
foreach ($in['sets'] as $set) {
    foreach ($set['cases'] as $i => $case) {
        $request = Request::create('/rules', 'POST', server: ['CONTENT_TYPE' => 'application/json', 'HTTP_ACCEPT' => 'application/json'], content: $in['bodies'][$case[0]]);
        $response = $kernel->handle($request);
        $answer = json_encode([$response->getStatusCode(), $response->getContent()], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
        $set['cases'][$i] = [$case[0], $answers[$answer] ??= count($answers)];
        $kernel->terminate($request, $response);
    }
    $sets[] = json_encode($set, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR);
}
$list = fn (array $rows): string => "[\n".implode(",\n", $rows)."\n]";
$version = json_encode(app()->version().' on PHP '.PHP_VERSION);
$bodies = array_map(fn (string $b): string => json_encode($b, JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR), $in['bodies']);
$recorded = gmdate('Y-m-d\TH:i:s\Z');
echo "{\n\"versions\": [{$version}],\n\"recorded\": \"{$recorded}\",\n\"bodies\": {$list($bodies)},\n\"answers\": {$list(array_map(strval(...), array_keys($answers)))},\n\"sets\": {$list($sets)}\n}\n";
