<?php
// ask.php <port> <dsn> <out>: every request over the same rows; the answers and what the table holds after each.
// The rows hold values Eloquent finds equal to the ones sent, written in another way.
[$_, $port, $dsn, $out] = $argv;
$d = new PDO($dsn, getenv('ASK_USER') ?: null, getenv('ASK_PASSWORD') ?: null, [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_TIMEOUT => 10]);
$pg = str_starts_with($dsn, 'pgsql');
$b = fn (?int $n) => $n === null ? 'NULL' : ($pg ? ($n ? 'true' : 'false') : $n);
$seed = function () use ($d, $b) {
    $d->exec('DELETE FROM lanterns');
    $d->exec("INSERT INTO lanterns (id, name, active, spare, payload, lit_at) VALUES (1,'a',{$b(1)},{$b(0)},'{\"a\":1,\"b\":[]}','2026-01-02 03:04:05'),(2,'b',{$b(2)},{$b(5)},'{ \"a\" : 1, \"b\" : [ ] }','2026-01-02 03:04:05.500000'),(3,'c',{$b(-1)},{$b(null)},NULL,NULL),(4,'d',{$b(0)},{$b(-3)},'[1,  2]','2026-01-02 03:04:05.000001')");
};
$cases = [['GET', 'lanterns', null]];
foreach ([1, 2, 3, 4] as $id) {
    $same = ['', 'a', 'b', 'c', 'd'][$id];
    foreach (['new', $same] as $name) {
        foreach ([[], ['active' => true], ['active' => false], ['spare' => true], ['spare' => false], ['spare' => null], ['payload' => ['a' => 1, 'b' => []]], ['payload' => ['b' => [], 'a' => 1]], ['payload' => [1, 2]], ['payload' => null], ['lit_at' => '2026-01-02 03:04:05'], ['lit_at' => '2026-01-02 03:04:06'], ['lit_at' => null], ['active' => true, 'spare' => true, 'payload' => ['a' => 1, 'b' => []], 'lit_at' => '2026-01-02 03:04:05']] as $more) {
            $cases[] = ['PUT', "lanterns/$id", ['name' => $name] + $more];
        }
        foreach ([true, false] as $active) {
            $cases[] = ['PUT', "lanterns/$id/whole", ['name' => $name, 'active' => $active, 'lit_at' => '2026-01-02 03:04:05']];
            $cases[] = ['POST', "lanterns/$id/set", ['name' => $name, 'active' => $active]];
            $cases[] = ['POST', 'lanterns/named', ['name' => $name, 'active' => $active]];
        }
    }
}
// A value of decoded JSON given to a `string` parameter.
foreach (['a', '5', '', 5, 0, -7, 1.5, 10.0, 1e25, 0.1, true, false, null, ['a'], []] as $name) {
    foreach (['loose', 'loose/returned', 'loose/returnedOrNull', 'strict', 'strict/returned', 'strict/returnedOrNull'] as $x) { $cases[] = ['POST', $x, ['sent' => json_encode(['name' => $name], JSON_PRESERVE_ZERO_FRACTION)]]; }
}
foreach (['asked', 'guarded'] as $path) {
    foreach (['', '?dir=', '?dir=asc', '?dir=ASC', '?dir=desc', '?dir=DESC', '?dir=down'] as $dir) {
        $cases[] = ['GET', "sorted/$path$dir", null];
    }
}
foreach (['falling', 'capitals', 'rising', 'down', 'missing'] as $path) {
    $cases[] = ['GET', "sorted/$path", null];
}
foreach (['asked', 'one', 'strict', 'loose', 'guarded'] as $path) {
    foreach (['1', '01', 'a', 'b'] as $code) {
        foreach ($path === 'asked' || $path === 'guarded' ? ['', '&strict=yes', '&strict=no'] : [''] as $strict) {
            $cases[] = ['GET', "listed/$path?code=$code$strict", null];
        }
    }
}
foreach (['', '0', '00', '-0', '1', '10', '010', '1e1', '1.0e1', '10x', '2.5', '2.50', 'abc', 'ABC', 'null', '9223372036854775807', '9223372036854775808', '9223372036854775809'] as $code) {
    $cases[] = ['GET', "listed/mixed?code=$code", null];
    $cases[] = ['GET', "listed/loose?code=$code", null];
}
$cases[] = ['GET', 'listed/mixed', null];
$cases[] = ['GET', 'listed/once', null];
foreach (['10', '1e1', '1E1', '1', '1.0', '1.50', '0.5', '9223372036854775808.0', '9223372036854775808', 'a', ''] as $code) {
    foreach (['exponent', 'capital', 'withWord', 'withDigit', 'half', 'whole', 'point', 'spaceBefore', 'spaceAfter', 'zero', 'past', 'held', 'constant', 'made', 'searched', 'service', 'serviceSearched', 'serviceGiven', 'serviceWords', 'guarded'] as $path) {
        $cases[] = ['GET', "written/$path?code=$code", null];
    }
    foreach (['held', 'constant', 'words', 'sent'] as $path) {
        $cases[] = ['GET', "plain/$path?code=$code&codes[]=1e1", null];
    }
}
// PHP answers moved/computed itself (test-mysql-types.sh reads the report): no PHP runs behind a target.
foreach (['written', 'plain'] as $path) {
    $cases[] = ['GET', "moved/$path", null];
}
$clean = fn (string $s) => preg_replace_callback('/(\d{4}-\d\d-\d\d)[ T](\d\d:\d\d:\d\d)(\.\d+)?Z?/', fn ($m) => abs(strtotime("$m[1] $m[2] UTC") - time()) < 7200 ? 'NOW' : $m[0], $s);
$r = [];
foreach ($cases as [$m, $path, $body]) {
    $seed();
    $text = $body === null ? '' : json_encode($body);
    $c = curl_init("http://127.0.0.1:$port/api/$path");
    curl_setopt_array($c, [CURLOPT_CUSTOMREQUEST => $m, CURLOPT_RETURNTRANSFER => true, CURLOPT_TIMEOUT => 20, CURLOPT_PROXY => '', CURLOPT_HTTPHEADER => ['Accept: application/json', 'Content-Type: application/json', 'Expect:']] + ($m === 'GET' ? [] : [CURLOPT_POSTFIELDS => $text]));
    $a = (string) curl_exec($c);
    $code = curl_getinfo($c, CURLINFO_RESPONSE_CODE);
    // A row made by the request has the next id, whatever the requests before it made.
    $a = preg_replace('/"id":([5-9]|\d\d+)/', '"id":"next"', $a);
    $rows = array_map(fn ($x) => json_encode(array_map(fn ($v, $i) => $v === null ? null : ($i === 0 && $v > 4 ? 'next' : (is_bool($v) ? (int) $v : (string) $v)), $x, array_keys($x))), $d->query('SELECT * FROM lanterns ORDER BY id')->fetchAll(PDO::FETCH_NUM));
    $r[] = ['case' => "$m $path $text", 'code' => $code, 'body' => $clean($a), 'rows' => $clean(json_encode($rows))];
}
file_put_contents($out, json_encode($r, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES));
echo count($r), " cases\n";
