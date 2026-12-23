<?php

declare(strict_types=1);

/*
 * row-rules.json: what the `exists` and `unique` rules answer over a table's rows, on SQLite and on
 * PostgreSQL: `[rule, value, SQLite's, PostgreSQL's]`, true for a value that passes, false for one
 * that doesn't, and "error" for a query the database refuses. From a Laravel app's directory, with an
 * empty PostgreSQL database:
 *
 *   APP_KEY=.. php <repo>/crates/cognate-gen/tests/fixtures/row-rules.php <host> <port> <user> <database> > <out>
 */
use Illuminate\Database\QueryException;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Validator;

$root = getcwd();
require $root.'/vendor/autoload.php';
$app = require $root.'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
config([
    'database.connections.lite' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => ''],
    'database.connections.pg' => ['driver' => 'pgsql', 'host' => $argv[1], 'port' => $argv[2], 'username' => $argv[3], 'password' => '', 'database' => $argv[4], 'charset' => 'utf8', 'prefix' => '', 'search_path' => 'public'],
]);
$setup = [
    'create table barges (id integer primary key, name varchar(40), berth integer, rate numeric(8, 2), draft double precision, afloat boolean)',
    "insert into barges values (1, 'rope', 3, 1.5, 0.1, true), (7, 'tin', null, 2, 7, false), (8, '7', 3, 7, 1.0, true), (9, null, 4, null, null, null)",
];
$rules = [
    'exists:barges', 'exists:barges,id', 'exists:barges,name', 'exists:barges,NULL', 'exists:barges,berth', 'exists:barges,rate',
    'exists:barges,draft', 'exists:barges,afloat', 'exists:barges,barges.id', 'exists:barges,hold', 'exists:skiffs,id',
    'exists:barges,id,berth,3', 'exists:barges,id,berth,NULL', 'exists:barges,id,berth,NOT_NULL', 'exists:barges,id,name,!rope',
    'exists:barges,id,berth,3,name,rope', 'exists:barges,id,berth,x', 'exists:"barges","id"',
    'unique:barges', 'unique:barges,id', 'unique:barges,name', 'unique:barges,berth', 'unique:barges,rate', 'unique:barges,afloat',
    'unique:barges,name,1', 'unique:barges,name,"1"', 'unique:barges,name,NULL', 'unique:barges,name,null,id', 'unique:barges,name,1,id',
    'unique:barges,name,3,berth', 'unique:barges,name,rope,name', 'unique:barges,name,x', 'unique:barges,name,NULL,id,berth,3',
    'unique:barges,id,1,id,berth,3', 'unique:barges,id,NULL,id,berth,NULL', 'unique:barges,id,NULL,id,name,!tin',
];
$values = [
    1, 7, 2, -1, '1', '7', '07', '7.0', '1.50', '1e0', 'rope', 'ROPE', 'abc', '0', '99999999999999999999', "it's", 1.5, 7.0, 0.1, true, false, null,
    [], [1], [1, 7], [1, 1, 7], ['1', 1], ['1', '01'], ['rope', 'tin'], ['rope', 'lead'], [2, 7], ['abc'], ['a' => 1],
];
$cases = [];
foreach ($rules as $rule) {
    foreach ($values as $value) {
        $cases[] = [$rule, $value];
    }
}
foreach (['lite', 'pg'] as $connection) {
    config(['database.default' => $connection]);
    foreach ($setup as $sql) {
        DB::statement($sql);
    }
    foreach ($cases as $i => $case) {
        try {
            $cases[$i][] = Validator::make(['id' => $case[1]], ['id' => [$case[0]]])->passes();
        } catch (QueryException) {
            $cases[$i][] = 'error';
        }
    }
}
$rows = array_map(static fn (array $case) => '    '.json_encode($case, JSON_UNESCAPED_SLASHES | JSON_PRESERVE_ZERO_FRACTION | JSON_THROW_ON_ERROR), $cases);
echo "{\n  \"setup\": ".json_encode($setup, JSON_THROW_ON_ERROR).",\n  \"cases\": [\n".implode(",\n", $rows)."\n  ]\n}\n";
