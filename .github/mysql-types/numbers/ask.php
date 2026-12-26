<?php
// ask.php <port> <dsn> <out>: every request over the same rows; the answers and what the tables hold after each.
[$_, $port, $dsn, $out] = $argv;
$d = new PDO($dsn, getenv('ASK_USER'), getenv('ASK_PASSWORD'), [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_TIMEOUT => 10]);
$tables = ['prices' => "(1,'a',1.50,2.00,0.1),(2,'b',NULL,0.00,NULL),(3,'c',-999999.99,999999.99,99999999999999999999999999999999999.999999999999999999999999999999),(4,'d',-0.00,0.01,-0.000000000000000000000000000001)",
    'soundings' => "(1,'a',12.30,0.1,0.3,0.1,0.1),(2,'b',NULL,1,NULL,NULL,NULL),(3,'c',-999.99,1.7976931348623157e308,2.2250738585072014e-308,3.4028234e38,1.17549435e-38),(4,'d',0.00,123456789.12345678,-0.0,16777216,1.23456789),(5,'e',100.00,1e15,1e22,-0.0,123456.789)",
    'births' => "(1,'a','2026-01-02','2026-07-02'),(2,'b',NULL,'1000-01-01'),(3,'c','9999-12-31','2026-03-29'),(4,'d','2024-02-29','1969-12-31'),(5,'e','2018-11-04','2018-11-04')",
    'days' => "(1,'a','2026-01-02'),(2,'b',NULL)"];
$seed = function () use ($d, $tables) { foreach ($tables as $t => $rows) { $d->exec("DELETE FROM `$t`"); $d->exec("ALTER TABLE `$t` AUTO_INCREMENT = 1"); if ($rows) { $d->exec("INSERT INTO `$t` VALUES $rows"); } } };
$cases = [];
$send = function (string $m, string $p, ?array $b = null) use (&$cases) { $cases[] = [$m, $p, 'application/json', $b === null ? '' : json_encode($b, JSON_PRESERVE_ZERO_FRACTION)]; if ($b && count(array_filter($b, 'is_string')) === count($b)) { $cases[] = [$m, $p, 'application/x-www-form-urlencoded', http_build_query($b)]; } };

foreach (['sounding', 'price', 'birth'] as $x) { foreach (['part', 'each', 'one', 'first'] as $y) { $send('GET', "some/$x/$y"); } }
foreach (['sounding', 'birth'] as $x) { foreach (['bound', 'list'] as $y) { $send('GET', "some/$x/$y"); } }
foreach (['prices', 'soundings', 'births'] as $p) { foreach (['', '/1', '/2', '/3', '/4', '/5', '/9'] as $x) { $send('GET', $p.$x); } }
foreach (['days', 'days/1', 'days/2', 'soundings/1/twice', 'soundings/2/twice', 'soundings/3/twice', 'soundings/4/twice', 'soundings/5/twice'] as $x) { $send('GET', $x); }
foreach ([1, 2, 3, 4] as $n) { $send('PUT', "prices/$n/name", ['name' => 'new']); }
$nums = [1, 1.5, 1.0, 12.3, 12.345, 12.355, 0.005, -0.0, 0, -1, 999.99, 999.999, 1000, 1e3, 1e15, 1e22, 0.1, 1234567.891, 0.30000000000000004, 1e-7, '1', '1.5', '1.50', '01.5', '+1.5', ' 1.5', '1e2', '.5', '5.', '12.345', '999999.995', null, '', 'x', true];
foreach ($nums as $v) {
    foreach (['raw', 'fixed'] as $c) { $send('POST', 'prices', ['name' => 'n', $c => $v]); $send('PUT', 'prices/1', ['name' => 'a', $c => $v]); }
    foreach (['percent', 'plain', 'dbl', 'four', 'fourcast'] as $c) { $send('POST', 'soundings', ['name' => 'n', $c => $v]); $send('PUT', 'soundings/1', ['name' => 'a', $c => $v]); }
    $send('POST', 'soundings/percent', ['name' => 'n', 'percent' => $v]); $send('POST', 'soundings/1/set', ['n' => $v]);
}
foreach (['prices', 'soundings', 'births'] as $p) { $send('POST', $p, ['name' => 'n']); }
foreach (['2026-05-06', '2026-05-06 07:08:09', '2026-05-06 23:30:00', '2026-05-06T23:30:00Z', '2026-05-06T01:30:00+03:00', '2026-01-02', '2024-02-29', '2025-02-29', '20260506', '0000-00-00', '1000-01-01', '9999-12-31', '2026-03-29 02:30:00', '2018-11-04', '2018-11-04 12:00:00', '2018-11-04 00:30:00', '2018-11-03 23:30:00', '2018-02-18', null, '', '0', 'x'] as $v) {
    foreach (['day', 'born'] as $c) { $send('POST', 'births', ['name' => 'n', $c => $v]); $send('PUT', 'births/1', ['name' => 'a', $c => $v]); }
    $send('POST', 'births/quiet', ['name' => 'n', 'day' => $v, 'born' => $v ?? '2026-05-06']); $send('POST', 'births/born', ['born' => $v]);
}

$r = [];
foreach ($cases as [$m, $path, $type, $b]) {
    $seed();
    $c = curl_init("http://127.0.0.1:$port/api/$path");
    curl_setopt_array($c, [CURLOPT_CUSTOMREQUEST => $m, CURLOPT_RETURNTRANSFER => true, CURLOPT_TIMEOUT => 20, CURLOPT_PROXY => '', CURLOPT_HTTPHEADER => ['Accept: application/json', "Content-Type: $type", 'Expect:']] + ($m === 'GET' ? [] : [CURLOPT_POSTFIELDS => $b]));
    $a = (string) curl_exec($c); $code = curl_getinfo($c, CURLINFO_RESPONSE_CODE);
    $a = preg_replace('/[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[0-9a-f]{4}-[0-9a-f]{12}/', 'UUID7', $a);
    $rows = []; foreach (array_keys($tables) as $q) { $rows[$q] = array_map(fn ($x) => json_encode(array_map(fn ($v) => $v === null ? null : preg_replace('/^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f-]{21}$/', 'UUID7', (string) $v), $x), JSON_UNESCAPED_UNICODE), $d->query("SELECT * FROM `$q` ORDER BY 1")->fetchAll(PDO::FETCH_NUM)); }
    $r[] = ['case' => "$m $path $b", 'code' => $code, 'body' => $a, 'rows' => json_encode($rows, JSON_UNESCAPED_UNICODE)];
}
file_put_contents($out, json_encode($r, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE));
echo count($r), " cases\n";
