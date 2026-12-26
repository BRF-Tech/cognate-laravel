<?php
// ask.php <port> <dsn> <out>: every request over the same rows; the answers and what the tables hold after each.
[$_, $port, $dsn, $out] = $argv;
$d = new PDO($dsn, getenv('ASK_USER'), getenv('ASK_PASSWORD'), [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_TIMEOUT => 10]);
$tables = ['items' => "(1,'acme','one'),(2,'ACME','upper'),(3,'1','num'),(4,'01','zero'),(5,'gone','lost'),(6,'acme ','space')",
    'shops' => "('acme','Acme','ab','open'),('1','One',NULL,NULL),('01','Zero one','ş','ş'),('café','Coffee','abcd',''),('2x','Two x','','1'),('0','Zero','z','0')",
    'moorings' => "('0193b1a0-0000-7000-8000-000000000001','t','0193b1a0-0000-4000-8000-0000000000ab'),('0193B1A0-0000-7000-8000-00000000000F','upper',NULL)"];
$seed = function () use ($d, $tables) { foreach ($tables as $t => $rows) { $d->exec("DELETE FROM `$t`"); $d->exec("ALTER TABLE `$t` AUTO_INCREMENT = 1"); if ($rows) { $d->exec("INSERT INTO `$t` VALUES $rows"); } } };
$cases = [];
$send = function (string $m, string $p, ?array $b = null) use (&$cases) { $cases[] = [$m, $p, 'application/json', $b === null ? '' : json_encode($b, JSON_PRESERVE_ZERO_FRACTION)]; if ($b && count(array_filter($b, 'is_string')) === count($b)) { $cases[] = [$m, $p, 'application/x-www-form-urlencoded', http_build_query($b)]; } };

foreach (['shop', 'mooring', 'item'] as $x) { foreach (['part', 'each', 'one', 'first'] as $y) { $send('GET', "some/$x/$y"); } }
foreach (['shops', 'shops/full', 'shops/counted', 'owned', 'wrong', 'moorings', 'owner/1', 'owner/2', 'owner/5', 'owner/6'] as $x) { $send('GET', $x); }
foreach (['acme', 'ACME', 'Acme%20', '%20acme', '1', '01', '1.0', '0', '00', 'cafe', 'caf%C3%A9', 'CAFE%CC%81', '2x', '2', 'gone', 'a%27b', str_repeat('a', 300)] as $k) {
    $send('GET', "shops/$k"); $send('GET', "loaded/$k"); $send('DELETE', "shops/$k"); $send('PUT', "shops/$k", ['name' => 'new']); $send('PUT', "shops/$k", ['id' => 'moved', 'name' => 'new']);
}
foreach (['new', 'NEW', 'acme', 'ACME', 'cafe', ' new ', '7', '007', 7, true, null, '', 'ş', '🐟', str_repeat('a', 255), str_repeat('a', 256)] as $k) { $send('POST', 'made', ['id' => $k, 'name' => 'n']); $send('POST', 'shops', ['id' => $k, 'name' => 'n']); }
$send('POST', 'shops', ['name' => 'n']);
foreach (['ab', 'abcd', 'abcde', 'a ', ' a', 'ş', '', null, 5] as $c) { $send('POST', 'shops', ['id' => 'q', 'name' => 'n', 'code' => $c]); $send('PUT', 'shops/acme', ['name' => 'Acme', 'code' => $c]); }
foreach (['open', 'OPEN', 'a ', 'ş', '', null, 5, 'abcdefghij', 'abcdefghijk'] as $c) { $send('POST', 'shops', ['id' => 'q', 'name' => 'n', 'type' => $c]); $send('PUT', 'shops/acme', ['name' => 'Acme', 'type' => $c]); }
foreach (['0193b1a0-0000-7000-8000-000000000001', '0193B1A0-0000-7000-8000-000000000001', '0193b1a0-0000-7000-8000-00000000000f', '0193b1a0-0000-7000-8000-000000000009', 'x', '1'] as $k) { $send('GET', "moorings/$k"); $send('PUT', "moorings/$k", ['name' => 'new']); }
foreach (['0193b1a0-0000-4000-8000-0000000000cd', 'x', null, str_repeat('a', 37)] as $o) { $send('POST', 'moorings', ['name' => 'n', 'other' => $o]); $send('PUT', 'moorings/0193b1a0-0000-7000-8000-000000000001', ['name' => 't', 'other' => $o]); }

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
