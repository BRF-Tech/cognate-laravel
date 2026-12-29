<?php
// ask.php <port> <dsn> <out>: every request over the same rows, then one run of the application's own
// worker (ASK_WORK); the answers, the rows, the cache's entries, and the jobs before and after the worker.
[$_, $port, $dsn, $out] = $argv;
$d = new PDO($dsn, getenv('ASK_USER'), getenv('ASK_PASSWORD'), [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_TIMEOUT => 10]);
$d->exec("SET time_zone = '+00:00'");
$own = match (true) {
    str_ends_with($dsn, 'types_php;charset=utf8mb4') => '',
    str_ends_with($dsn, 'types_go;charset=utf8mb4') => 'cognate_go_',
    default => 'cognate_',
};
$seed = function (array $cache) use ($d, $own) {
    foreach (['tides', 'cache', "{$own}jobs", "{$own}failed_jobs"] as $t) { $d->exec("DELETE FROM `$t`"); }
    $d->exec('ALTER TABLE `tides` AUTO_INCREMENT = 1');
    $d->exec("INSERT INTO `tides` VALUES (1,'Café',3),(2,'cafe ',7),(3,'pier',5)");
    $s = $d->prepare('INSERT INTO `cache` VALUES (?, ?, ?)');
    foreach ($cache as [$key, $value, $left]) { $s->execute([$key, $value, time() + $left]); }
};
$rows = fn (string $sql) => json_encode($d->query($sql)->fetchAll(PDO::FETCH_NUM), JSON_UNESCAPED_UNICODE);
$held = function () use ($d, $rows) {
    // How long an entry is kept, to the minute.
    $cache = [];
    foreach ($d->query('SELECT * FROM `cache` ORDER BY `key`')->fetchAll(PDO::FETCH_NUM) as [$k, $v, $at]) { $cache[] = [$k, $v, (int) round(($at - time()) / 60)]; }

    return $rows('SELECT * FROM `tides` ORDER BY id').' cache '.json_encode($cache, JSON_UNESCAPED_UNICODE);
};
$queued = fn () => 'jobs '.$rows("SELECT queue, attempts FROM `{$own}jobs` ORDER BY id").' failed '.$rows("SELECT connection, queue FROM `{$own}failed_jobs` ORDER BY id");
$p = 'tide_';
$card = serialize(['spot' => 'kept', 'level' => 1, 'high' => true, 'half' => 1.25, 'none' => null]);
$caches = [
    'empty' => [],
    'kept' => [["{$p}tide:1:peers", 'i:77;', 300], ["{$p}tide:1:card", $card, 300]],
    'old' => [["{$p}tide:1:peers", 'i:77;', -5], ["{$p}tide:1:card", $card, -5]],
    'cased' => [["{$p}TIDE:1:peers", 'i:77;', 300], ["{$p}Tide:1:card", $card, 300]],
    'null' => [["{$p}tide:1:peers", 'N;', 300], ["{$p}tide:1:card", 'N;', 300]],
    'text' => [["{$p}tide:1:peers", 's:2:"12";', 300], ["{$p}tide:1:card", 's:1:"x";', 300]],
    'others' => [["{$p}tide:2:peers", 'i:5;', 300], ['tide:1:peers', 'i:6;', 300]],
];
$cases = [['GET', 'tides/1', null, 'empty'], ['GET', 'tides/9', null, 'empty']];
foreach (array_keys($caches) as $c) {
    foreach (['GET cached/peers', 'GET cached/card', 'POST cached/twice', 'POST cached/forget'] as $x) { [$m, $path] = explode(' ', $x); $cases[] = [$m, "$path/1", $m === 'POST' ? [] : null, $c]; }
}
foreach (['Café', 'CAFE', 'pier', 'none', '5'] as $s) { foreach ([4, -1, 2147483648] as $l) { $cases[] = ['POST', 'level', ['spot' => $s, 'level' => $l], 'empty']; } }
foreach (['calm', 'rough', "ş'x", str_repeat('a', 41)] as $s) { $cases[] = ['POST', 'add', ['spot' => $s], 'empty']; }
$cases[] = ['POST', 'level', ['spot' => 'x'], 'empty'];
foreach ([1, 3, 9] as $id) { foreach (['commit', 'undo'] as $x) { $cases[] = ['POST', "$x/$id", [], 'empty']; } }
$r = [];
foreach ($cases as [$m, $path, $b, $c]) {
    $seed($caches[$c]);
    $before = $held().' '.$queued();
    $h = curl_init("http://127.0.0.1:$port/api/$path");
    curl_setopt_array($h, [CURLOPT_CUSTOMREQUEST => $m, CURLOPT_RETURNTRANSFER => true, CURLOPT_TIMEOUT => 20, CURLOPT_PROXY => '', CURLOPT_HTTPHEADER => ['Accept: application/json', 'Content-Type: application/json', 'Expect:', 'Host: localhost']] + ($m === 'GET' ? [] : [CURLOPT_POSTFIELDS => json_encode($b)]));
    $a = (string) curl_exec($h);
    $one = ['case' => "$m $path ".($b ? json_encode($b, JSON_UNESCAPED_UNICODE) : '')." cache=$c", 'code' => curl_getinfo($h, CURLINFO_RESPONSE_CODE), 'body' => $a, 'rows' => $held().' '.$queued(), 'seed' => $before];
    if ($m === 'POST' && ! str_starts_with($path, 'cached/') && $one['code'] !== 501) {
        // The default queue, then the slow one.
        foreach (['default', 'slow'] as $queue) {
            exec('timeout 60 '.getenv('ASK_WORK')." --queue=$queue 2>&1", $said, $exit);
            $one["worked $queue"] = "exit $exit ".$held().' '.$queued();
            if ($exit !== 0) { fwrite(STDERR, implode("\n", array_slice($said, -8))."\n"); }
        }
    }
    $r[] = $one;
}
file_put_contents($out, json_encode($r, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE));
echo count($r), " cases\n";
