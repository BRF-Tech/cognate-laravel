<?php

// ask.php <dsn> php: PHP's side of the database, as JSON: every table that isn't the generated app's
// queue, with its columns and rows, and PHP's own rows of `migrations`.
// ask.php <dsn> <sql>: runs the statement; the first column of its rows, one a line.
$db = new PDO($argv[1], getenv('ASK_USER') ?: null, getenv('ASK_PASSWORD') ?: null);
$db->setAttribute(PDO::ATTR_ERRMODE, PDO::ERRMODE_EXCEPTION);
$driver = $db->getAttribute(PDO::ATTR_DRIVER_NAME);
if ($argv[2] !== 'php') {
    $answer = $db->query($argv[2]);
    if ($answer->columnCount() > 0) {
        foreach ($answer->fetchAll(PDO::FETCH_NUM) as $row) {
            echo $row[0], "\n";
        }
    }
    exit;
}
$tables = $db->query(match ($driver) {
    'sqlite' => "select name from sqlite_master where type = 'table' and name not like 'sqlite!_%' escape '!' order by name",
    'pgsql' => "select tablename from pg_tables where schemaname = 'public' order by tablename",
    'mysql' => 'select table_name from information_schema.tables where table_schema = database() order by table_name',
})->fetchAll(PDO::FETCH_COLUMN);
$all = [];
foreach ($tables as $table) {
    if (str_starts_with($table, 'cognate_')) {
        continue;
    }
    $columns = $db->query(match ($driver) {
        'sqlite' => "select sql from sqlite_master where tbl_name = '$table' order by name",
        'pgsql' => "select column_name, data_type, is_nullable, column_default from information_schema.columns where table_schema = 'public' and table_name = '$table' order by ordinal_position",
        'mysql' => "select column_name, column_type, is_nullable, column_default, extra, collation_name from information_schema.columns where table_schema = database() and table_name = '$table' order by ordinal_position",
    })->fetchAll(PDO::FETCH_NUM);
    $rows = $db->query("select * from $table")->fetchAll(PDO::FETCH_ASSOC);
    if ($table === 'migrations') {
        $rows = array_values(array_filter($rows, fn ($row) => ! str_contains($row['migration'], '_cognate_')));
    }
    $rows = array_map(json_encode(...), $rows);
    sort($rows);
    $all[$table] = [$columns, $rows];
}
echo json_encode($all, JSON_PRETTY_PRINT | JSON_THROW_ON_ERROR), "\n";
