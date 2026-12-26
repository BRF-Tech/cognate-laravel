<?php

// settings.php <laravel> <directory>: the session PHP opens on MySQL with a config/database.php that
// leaves out one setting of the `mysql` connection, or gives it another value. `strict` and the rest
// may be left to the server, so its own sql_mode is another one while this runs. Each case's file goes
// to the directory, and its answer to stdout: `same` as with Laravel's own file, or `other`.
use Illuminate\Database\Connectors\ConnectionFactory;
use Illuminate\Foundation\Application;
use Illuminate\Foundation\Bootstrap\LoadConfiguration;

[, $laravel, $dir] = $argv;
require "$laravel/vendor/autoload.php";
$own = [
    'driver' => "'mysql'",
    'host' => "env('DB_HOST', '127.0.0.1')",
    'port' => "env('DB_PORT', '3306')",
    'database' => "env('DB_DATABASE', 'laravel')",
    'username' => "env('DB_USERNAME', 'root')",
    'password' => "env('DB_PASSWORD', '')",
    'charset' => "'utf8mb4'",
    'collation' => "'utf8mb4_unicode_ci'",
    'strict' => 'true',
];
$modes = "['NO_ENGINE_SUBSTITUTION', 'ONLY_FULL_GROUP_BY', 'STRICT_TRANS_TABLES', 'NO_ZERO_IN_DATE', 'NO_ZERO_DATE', 'ERROR_FOR_DIVISION_BY_ZERO']";
// What the connection has instead: `null` leaves the setting out.
$cases = [
    'own' => [],
    'strict-left-out' => ['strict' => null],
    'strict-null' => ['strict' => 'null'],
    'strict-false' => ['strict' => 'false'],
    'modes-of-strict' => ['strict' => null, 'modes' => $modes],
    'modes-over-strict' => ['strict' => 'false', 'modes' => $modes],
    'modes-null' => ['modes' => 'null'],
    'modes-none' => ['modes' => '[]'],
    'charset-left-out' => ['charset' => null],
    'charset-null' => ['charset' => 'null'],
    'collation-left-out' => ['collation' => null],
    'collation-null' => ['collation' => 'null'],
    'prefix-null' => ['prefix' => 'null'],
    'prefix' => ['prefix' => "'p_'"],
    'engine' => ['engine' => "'InnoDB'"],
    'options-null' => ['options' => 'null'],
    'url-null' => ['url' => 'null', 'unix_socket' => 'null'],
    'timezone-null' => ['timezone' => 'null'],
    'isolation-null' => ['isolation_level' => 'null'],
    'isolation' => ['isolation_level' => "'READ COMMITTED'"],
];
$files = [
    'no-file' => null,
    'no-connections' => "<?php\n\nreturn ['default' => 'mysql'];\n",
    'no-mysql' => "<?php\n\nreturn ['default' => 'mysql', 'connections' => ['other' => ['driver' => 'sqlite', 'database' => ':memory:']]];\n",
    'unmerged' => null,
];
foreach ($cases as $name => $changes) {
    $items = '';
    foreach (array_filter([...$own, ...$changes], fn ($value) => $value !== null) as $key => $value) {
        $items .= "        '$key' => $value,\n";
    }
    $files[$name] = "<?php\n\nreturn ['default' => 'mysql', 'connections' => [\n    'mysql' => [\n$items    ],\n]];\n";
}
$session = function (string $name, ?string $file) use ($laravel, $dir): string {
    @mkdir("$dir/$name", recursive: true);
    if ($file !== null) {
        file_put_contents("$dir/$name/database.php", $file);
    }
    $app = new Application($laravel);
    $app->useConfigPath("$dir/$name");
    if ($name === 'unmerged') {
        $app->dontMergeFrameworkConfiguration();
    }
    (new LoadConfiguration)->bootstrap($app);
    $config = $app->make('config')->get('database.connections.mysql');
    if ($config === null) {
        return 'no connection';
    }
    $connection = (new ConnectionFactory($app))->make($config, 'mysql');
    $row = (array) $connection->selectOne('SELECT @@SESSION.sql_mode AS mode, @@SESSION.character_set_client AS client, @@SESSION.character_set_results AS results, @@SESSION.collation_connection AS collation, @@SESSION.time_zone AS zone, @@SESSION.transaction_isolation AS isolation');
    $set = explode(',', $row['mode']);
    sort($set);

    return json_encode(['mode' => implode(',', $set)] + $row + ['prefix' => $connection->getTablePrefix()]);
};
$stock = $session('no-file', null);
foreach ($files as $name => $file) {
    $read = $session($name, $file);
    echo "SETTING $name ", $read === $stock ? 'same' : 'other', " $read\n";
}
