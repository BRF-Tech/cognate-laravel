<?php
// ask.php <port> <dsn> <out>: every request over the same rows; the answers and what the tables hold after each.
[$_, $port, $dsn, $out] = $argv;
$d = new PDO($dsn, getenv('ASK_USER'), getenv('ASK_PASSWORD'), [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_TIMEOUT => 10]);
$key = base64_decode(substr(getenv('APP_KEY'), 7));
// Laravel's Crypt::encryptString() and decryptString(): a target's text opens with the same key.
$seal = function (string $text) use ($key) {
    $iv = random_bytes(16); $value = openssl_encrypt($text, 'aes-256-cbc', $key, 0, $iv);
    return base64_encode(json_encode(['iv' => base64_encode($iv), 'value' => $value, 'mac' => hash_hmac('sha256', base64_encode($iv).$value, $key), 'tag' => ''], JSON_UNESCAPED_SLASHES));
};
$open = function (?string $text) use ($key) {
    $p = json_decode((string) base64_decode((string) $text, true), true);
    if (! is_array($p) || ! hash_equals(hash_hmac('sha256', $p['iv'].$p['value'], $key), $p['mac'])) { return $text; }
    return 'SEALED '.openssl_decrypt($p['value'], 'aes-256-cbc', $key, 0, base64_decode($p['iv']));
};
$rows = ['lockers' => [[1, 'a', 'tok', 3, $seal('one')], [2, 'b', null, 0, null], [3, 'c', '', 4294967295, $seal('')], [4, 'd', 'x', 1, 'broken'], [5, 'e', 'x', 1, $seal("çok uzun \u{1F512}")]],
    'letters' => [[1, 'a', $seal('dear')], [2, 'b', 'broken'], [3, 'c', $seal('')]]];
$seed = function () use ($d, $rows) {
    foreach ($rows as $t => $list) {
        $d->exec("DELETE FROM `$t`"); $d->exec("ALTER TABLE `$t` AUTO_INCREMENT = 1");
        foreach ($list as $row) { $d->prepare("INSERT INTO `$t` VALUES (".implode(',', array_fill(0, count($row), '?')).')')->execute($row); }
    }
};
$cases = [];
$send = function (string $m, string $p, ?array $b = null) use (&$cases) { $cases[] = [$m, $p, $b === null ? '' : json_encode($b)]; };
foreach (['lockers' => 5, 'letters' => 3] as $p => $n) {
    $send('GET', $p); $send('GET', "$p/9");
    foreach (range(1, $n) as $x) { $send('GET', "$p/$x"); $send('GET', "$p/$x/open"); }
}
foreach ([1, 2, 3, 4, 5] as $n) {
    $send('PUT', "lockers/$n/name", ['name' => 'new']); $send('PUT', "lockers/$n", ['name' => 'new', 'token' => 't2', 'uses' => 7]);
    foreach (['one', 'two', '', null, 'broken'] as $v) { $send('PUT', "lockers/$n", ['name' => 'a', 'code' => $v]); }
}
foreach ([1, 2, 3] as $n) { foreach (['dear', 'other', 'broken'] as $v) { $send('PUT', "letters/$n", ['name' => 'a', 'body' => $v]); } }
foreach (['one', '', null, 'ç 🔒', str_repeat('x', 3000), 5] as $v) {
    foreach (['token', 'code', 'uses'] as $c) { $send('POST', 'lockers', ['name' => 'n', $c => $v]); }
    $send('POST', 'letters', ['name' => 'n', 'body' => $v]);
}
$send('POST', 'lockers', ['name' => 'n']); $send('POST', 'letters', ['name' => 'n']);

$r = [];
foreach ($cases as [$m, $path, $b]) {
    $seed();
    $c = curl_init("http://127.0.0.1:$port/api/$path");
    curl_setopt_array($c, [CURLOPT_CUSTOMREQUEST => $m, CURLOPT_RETURNTRANSFER => true, CURLOPT_TIMEOUT => 20, CURLOPT_PROXY => '', CURLOPT_HTTPHEADER => ['Accept: application/json', 'Content-Type: application/json', 'Expect:']] + ($m === 'GET' ? [] : [CURLOPT_POSTFIELDS => $b]));
    $a = (string) curl_exec($c); $code = curl_getinfo($c, CURLINFO_RESPONSE_CODE);
    $held = []; foreach (array_keys($rows) as $t) { $held[$t] = array_map(fn ($x) => json_encode([...array_slice($x, 0, -1), $open(end($x))], JSON_UNESCAPED_UNICODE), $d->query("SELECT * FROM `$t` ORDER BY 1")->fetchAll(PDO::FETCH_NUM)); }
    $r[] = ['case' => "$m $path ".substr($b, 0, 200), 'code' => $code, 'body' => $a, 'rows' => json_encode($held, JSON_UNESCAPED_UNICODE)];
}
file_put_contents($out, json_encode($r, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE));
echo count($r), " cases\n";
