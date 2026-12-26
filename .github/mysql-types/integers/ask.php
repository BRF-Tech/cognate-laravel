<?php
// ask.php <port> <dsn> <out>: every request over the same rows; the answers and what the tables hold after each.
[$_, $port, $dsn, $out] = $argv;
$d = new PDO($dsn, getenv('ASK_USER'), getenv('ASK_PASSWORD'), [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_TIMEOUT => 10]);
$range = ['ti' => [-128, 127], 'tu' => [0, 255], 'si' => [-32768, 32767], 'su' => [0, 65535], 'mi' => [-8388608, 8388607], 'mu' => [0, 16777215], 'i' => [-2147483648, 2147483647], 'iu' => [0, 4294967295], 'b' => [PHP_INT_MIN, PHP_INT_MAX], 'bu' => [0, PHP_INT_MAX]];
$col = implode(',', array_keys($range));
$seed = function () use ($d, $range, $col) {
    foreach (['gauges', 'flags', 'smalls'] as $x) { $d->exec("TRUNCATE TABLE $x"); }
    $row = fn (int $i) => implode(',', array_map(fn ($r) => $i === 2 ? 5 : $r[$i], $range));
    $d->exec("INSERT INTO gauges (id, kind, $col) VALUES (1,'was',{$row(2)}),(2,'min',{$row(0)}),(3,'max',{$row(1)})");
    $d->exec("INSERT INTO gauges (id, kind) VALUES (4,'null')");
    $d->exec("INSERT INTO flags (id, name, active, maybe, raw, wide, created_at, updated_at) VALUES (1,'one',1,1,1,1,'2026-01-02 03:04:05','2026-01-02 03:04:05'),(2,'none',0,NULL,0,NULL,NULL,NULL),(3,'two',2,2,2,256,NULL,NULL),(4,'minus',-1,-1,-1,-1,NULL,NULL)");
    $d->exec("INSERT INTO smalls (id, name, stock, part_id) VALUES (1,'a',7,-3),(4294967290,'z',0,2147483647)");
};
$cases = [];
$send = function (string $m, string $p, ?array $b = null, bool $form = false) use (&$cases) {
    $cases[] = [$m, $p, 'application/json', $b === null ? '' : json_encode($b, JSON_PRESERVE_ZERO_FRACTION)];
    if ($form && count(array_filter($b, 'is_string')) === count($b)) { $cases[] = [$m, $p, 'application/x-www-form-urlencoded', http_build_query($b)]; }
};
$odd = [2, '2', '+2', ' 2', '2 ', '02', '-0', '-1', 2.0, 2.5, '2.5', '1e3', true, false, null, '', 'abc', '99999999999999999999', '9223372036854775808', 1e20];
foreach (['gauges', 'meters'] as $p) {
    foreach ($range as $c => [$lo, $hi]) {
        $edges = is_int($lo - 1) ? [$lo - 1] : [];
        if (is_int($hi + 1)) { $edges[] = $hi + 1; }
        $edges = [...$edges, $lo, $hi];
        foreach ([...$edges, ...array_map('strval', $edges), ...($c === 'iu' || $c === 'ti' || $c === 'bu' ? $odd : [2, '2', null, -1])] as $v) {
            $send('POST', $p, ['kind' => 'new', $c => $v], true);
            $send('PUT', "$p/1", ['kind' => 'was', $c => $v], true);
        }
    }
    $send('PUT', "$p/1", ['kind' => 'was', 'i' => 5]); $send('PUT', "$p/1", ['kind' => 'was', 'i' => '5']); $send('POST', $p, ['kind' => 'bare']);
    foreach (['', '/1', '/2', '/3', '/4', '/9', '/1x', '/01', '/99999999999999999999', '/sorted', '/equal', '/below', '/negative', '/other', '/first', '/total'] as $x) { $send('GET', $p.$x); }
    foreach ([1, 2, 3, 4] as $n) { foreach (['up', 'down', 'more'] as $x) { $send('POST', "$p/$n/$x"); } }
    foreach ([...$odd, -1, 4294967295, 4294967296, [1]] as $v) { $send('POST', "$p/1/set", ['n' => $v]); }
    $send('POST', "$p/1/set", []);
}
$bools = [true, false, 1, 0, '1', '0', 2, '2', -1, null, 'true', '', 1.0];
foreach ($bools as $v) {
    foreach (['active', 'maybe', 'wide'] as $c) {
        $b = [...['name' => 'n', 'active' => true], ...[$c => $v]];
        $send('POST', 'flags/cast', $b); foreach ([1, 2, 3, 4] as $n) { $send('PUT', "flags/$n", $b); }
        $send('POST', 'flags', ['name' => 'n', $c => $v], true);
    }
    $send('POST', 'flags', ['name' => 'n', 'raw' => $v], true);
    foreach ([1, 2, 3, 4] as $n) { $send('PUT', "flags/$n", ['name' => 'a', 'active' => true, 'raw' => $v]); }
}
$send('POST', 'flags', ['name' => 'n'], true);
foreach (['flag', 'gauge', 'meter', 'small'] as $x) { foreach (['part', 'each', 'one', 'first'] as $y) { $send('GET', "some/$x/$y"); } }
foreach (['', '/1', '/2', '/3', '/4', '/active', '/idle', '/raw', '/sorted'] as $x) { $send('GET', "flags$x"); }
foreach ([1, '1', 0, -5, 2147483647, 2147483648, '7', null] as $v) { $send('POST', 'smalls', ['name' => 's', 'part_id' => $v], true); }
foreach (['/1', '/4294967290', '/5', '/9999999999'] as $x) { $send('GET', "smalls$x"); $send('DELETE', "smalls$x"); }
$big = count($cases); foreach (['', '/3', '/sorted', '/5'] as $x) { $send('GET', "gauges$x"); $send('GET', "meters$x"); }
$clean = fn (string $s) => preg_replace_callback('/(\d{4}-\d\d-\d\d)[ T](\d\d:\d\d:\d\d)(\.\d+)?Z?/', fn ($m) => abs(strtotime("$m[1] $m[2] UTC") - time()) < 7200 ? 'NOW' : $m[0], $s);
$r = [];
foreach ($cases as $i => [$m, $path, $type, $b]) {
    $seed();
    if ($i >= $big) { $d->exec("INSERT INTO gauges (id, kind, bu) VALUES (5,'huge',18446744073709551615)"); }
    $c = curl_init("http://127.0.0.1:$port/api/$path");
    curl_setopt_array($c, [CURLOPT_CUSTOMREQUEST => $m, CURLOPT_RETURNTRANSFER => true, CURLOPT_TIMEOUT => 20, CURLOPT_PROXY => '', CURLOPT_HTTPHEADER => ['Accept: application/json', "Content-Type: $type", 'Expect:']] + ($m === 'GET' ? [] : [CURLOPT_POSTFIELDS => $b]));
    $a = (string) curl_exec($c); $code = curl_getinfo($c, CURLINFO_RESPONSE_CODE);
    $rows = []; foreach (['gauges', 'flags', 'smalls'] as $q) { $rows[$q] = array_map(fn ($x) => json_encode(array_map(fn ($v) => $v === null ? null : (string) $v, $x)), $d->query("SELECT * FROM $q ORDER BY id")->fetchAll(PDO::FETCH_NUM)); }
    $r[] = ['case' => "$m $path $b".($i >= $big ? ' (huge)' : ''), 'code' => $code, 'body' => $clean($a), 'rows' => $clean(json_encode($rows))];
}
file_put_contents($out, json_encode($r, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE));
echo count($r), " cases\n";
