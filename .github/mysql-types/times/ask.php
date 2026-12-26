<?php
// ask.php <port> <dsn> <out>: every request over the same rows; the answers and what the tables hold after each.
[$_, $port, $dsn, $out] = $argv;
$d = new PDO($dsn, getenv('ASK_USER'), getenv('ASK_PASSWORD'), [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_TIMEOUT => 10]);
$d->exec("SET time_zone = '+00:00'");
$long = str_repeat('ş', 40000);
$seed = function () use ($d, $long) {
    $d->exec('TRUNCATE TABLE stamps'); $d->exec('TRUNCATE TABLE raws');
    $d->exec("INSERT INTO stamps (id, name, expires_at, needed_at, starts_on, exact_at, exact_on, body, small, big) VALUES (1,'one','2026-01-02 03:04:05','2026-07-02 03:04:05','2026-01-02 03:04:05','2026-01-02 03:04:05.123456','2026-01-02 03:04:05.000001','b','s','g'),(2,'none',NULL,'2026-01-01 00:00:00',NULL,NULL,NULL,NULL,NULL,NULL),(3,'edge','1970-01-01 00:00:01','2038-01-19 03:14:07','9999-12-31 23:59:59','2026-03-29 01:30:00','1000-01-01 00:00:00','','',''),(4,'fold','2026-10-25 00:30:00','2026-10-25 01:30:00','2026-10-25 02:30:00','2026-10-25 00:30:00.5','2026-03-29 02:30:00','satır\n','ığüş','".str_repeat('ş', 100)."')");
    $d->exec("INSERT INTO raws (id, name, seen_at) VALUES (1,'r','2026-01-02 03:04:05'),(2,'s','2026-07-02 03:04:05')");
};
$cases = [];
$send = function (string $m, string $p, ?array $b = null) use (&$cases) { $cases[] = [$m, $p, 'application/json', $b === null ? '' : json_encode($b)]; if ($b !== null && count(array_filter($b, 'is_string')) === count($b)) { $cases[] = [$m, $p, 'application/x-www-form-urlencoded', http_build_query($b)]; } };
foreach (['stamp'] as $x) { foreach (['part', 'bound', 'list', 'each', 'one', 'first'] as $y) { $send('GET', "some/$x/$y"); } }
foreach (['stamps', 'stamps/1', 'stamps/2', 'stamps/3', 'stamps/4', 'stamps/9', 'raws', 'raws/1', 'quiets'] as $x) { $send('GET', $x); }
foreach (['expires_at', 'needed_at', 'starts_on', 'exact_at', 'exact_on'] as $c) {
    foreach (['2026-05-06 07:08:09', '2026-05-06', '2026-05-06T07:08:09Z', '2026-05-06T07:08:09+03:00', '2026-05-06 07:08:09.654321', '2026-01-02 03:04:05', '1970-01-01 00:00:01', '1969-12-31 23:59:59', '2038-01-19 03:14:08', '2026-03-29 02:30:00', '2026-10-25 02:30:00', '0000-00-00 00:00:00', null, '', 'x'] as $v) {
        $send('POST', 'stamps', ['name' => 'n', $c => $v]); $send('PUT', 'stamps/1', ['name' => 'one', $c => $v]);
    }
}
foreach (['body', 'small', 'big'] as $c) { foreach (['', ' ', 'a b ', "satır\nığüş", '🐟', str_repeat('a', 255), str_repeat('a', 256), str_repeat('ş', 128), $long, null, 5] as $v) { $send('POST', 'stamps', ['name' => 'n', $c => $v]); $send('PUT', 'stamps/1', ['name' => 'one', $c => $v]); } }
$send('POST', 'stamps', ['name' => 'n']); $send('POST', 'stamps/2/now'); $send('PUT', 'quiets/1', ['name' => 'q']); $send('PUT', 'quiets/2', ['name' => 's']);
$near = fn (string $t) => abs(strtotime($t) - time()) < 4 * 3600;
$clean = fn (string $s) => preg_replace_callback('/\d{4}-\d\d-\d\d[ T]\d\d:\d\d:\d\d(\.\d+)?Z?/', fn ($m) => $near(rtrim(preg_replace('/\.\d+/', '', $m[0]), 'Z').' UTC') ? 'NOW'.strlen($m[0]) : $m[0], $s);
$r = [];
foreach ($cases as [$m, $path, $type, $b]) {
    $seed();
    $c = curl_init("http://127.0.0.1:$port/api/$path");
    curl_setopt_array($c, [CURLOPT_CUSTOMREQUEST => $m, CURLOPT_RETURNTRANSFER => true, CURLOPT_TIMEOUT => 20, CURLOPT_PROXY => '', CURLOPT_HTTPHEADER => ['Accept: application/json', "Content-Type: $type", 'Expect:']] + ($m === 'GET' ? [] : [CURLOPT_POSTFIELDS => $b]));
    $a = (string) curl_exec($c); $code = curl_getinfo($c, CURLINFO_RESPONSE_CODE);
    $rows = []; foreach (['stamps', 'raws'] as $q) { $rows[$q] = array_map(fn ($x) => json_encode(array_map(fn ($v) => $v === null ? null : (strlen((string) $v) > 600 ? md5($v).strlen($v) : (string) $v), $x), JSON_UNESCAPED_UNICODE), $d->query("SELECT * FROM $q ORDER BY id")->fetchAll(PDO::FETCH_NUM)); }
    $r[] = ['case' => "$m $path ".substr($b, 0, 160), 'code' => $code, 'body' => $clean(strlen($a) > 60000 ? md5($a).strlen($a) : $a), 'rows' => $clean(json_encode($rows, JSON_UNESCAPED_UNICODE))];
}
file_put_contents($out, json_encode($r, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE));
echo count($r), " cases\n";
