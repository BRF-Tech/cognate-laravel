<?php
// ask.php <port> <dsn> <out>: every request over the same rows; the answers and what the tables hold after each.
// Names that differ only in case, accents or spaces, and ones that start with a number.
[$_, $port, $dsn, $out] = $argv;
$d = new PDO($dsn, getenv('ASK_USER'), getenv('ASK_PASSWORD'), [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_TIMEOUT => 10]);
$tables = [
    'boat_quay' => '(1,1,1),(2,1,2),(3,2,2)',
    'hands' => "(1,1,'ana',2),(2,1,'Ana ',0),(3,2,'bo',5),(4,3,'5th',1)",
    'boats' => "(1,'alpha',3,1,'2024-01-02 03:04:05',1,NULL,NULL,NULL),(2,'Café',7,1,NULL,2,'2024-01-01 00:00:00','2024-01-01 00:00:00',NULL),(3,'5 oars',1,0,'2024-01-02 03:04:06',NULL,NULL,NULL,NULL),(4,'ALPHA ',7,1,NULL,NULL,NULL,NULL,NULL),(5,'gone',3,1,NULL,1,NULL,NULL,'2024-02-02 00:00:00')",
    'quays' => "(1,'north'),(2,'south')",
    'fares' => "(1,9.99,0.1,'2024-02-29'),(2,10,0.30000000000000004,NULL),(3,0,1e20,'2024-03-01'),(4,1,1,CURDATE()),(5,1,1,CURDATE() + INTERVAL 40 DAY)",
    'entries' => "(1,'Café','cafe'),(2,'Beta','beta')",
    'barges' => "(1,'Café'),(2,'Beta')",
    'flags' => "(1,'x','5th'),(2,'y','red'),(3,'Z','Beta')",
    'moorings' => "('0','zero'),('1','5 oars'),('1.5','0'),('5','5'),('abc','beta'),('','none'),('10','1.5'),('1.0E+25','1')",
    'guests' => "(1,'x','sail',9,NULL),(2,'x','sail',3,NULL),(3,'x','row',1,NULL),(4,'y','sail',0,NULL),(5,'x','sail',2,'2024-01-01 00:00:00'),(6,'z','sail',3,NULL),(7,'x','row',0,NULL)",
];
$seed = function () use ($d, $tables) {
    foreach (array_keys($tables) as $t) { $d->exec("DELETE FROM `$t`"); }
    foreach (array_reverse($tables) as $t => $rows) { $d->exec("ALTER TABLE `$t` AUTO_INCREMENT = 1"); $d->exec("INSERT INTO `$t` VALUES $rows"); }
};
$cases = [];
$send = function (string $m, string $p, ?array $b = null) use (&$cases) {
    $cases[] = [$m, $p, 'application/json', $b === null ? '' : json_encode($b, JSON_PRESERVE_ZERO_FRACTION)];
    if ($b && count(array_filter($b, 'is_string')) === count($b)) { $cases[] = [$m, $p, 'application/x-www-form-urlencoded', http_build_query($b)]; }
};
foreach (['bykey', 'byname', 'last', 'number', 'above', 'active', 'text', 'group', 'either', 'eitherof', 'among', 'amongnames', 'outside', 'empty', 'held', 'pattern', 'sailed', 'names', 'totals', 'paged', 'paged?page=2', 'paged?page=9', 'crewed', 'counted', 'part', 'fares', 'numbered', 'loosepart', 'days', 'nextmonth', 'guests/list'] as $x) { $send('GET', $x); }
foreach (['1', '01', '1x', '1.0', '5', '9', 'x', '-1', '%201'] as $k) { $send('GET', "find/$k"); $send('GET', "boats/$k"); $send('GET', "hands/$k"); $send('DELETE', "boats/$k"); $send('PUT', "boats/$k", ['name' => 'new', 'berth' => 4]); }
foreach (['alpha', 'ALPHA', 'alpha%20', 'cafe', 'CAF%C3%89', '5', '5%20oars', 'gone', 'none'] as $k) { $send('GET', "called/$k"); }
$values = ['alpha', 'ALPHA', 'cafe', 'gone', '5', '5 oars', '0', '', 'none', "a'b", 5, 0, 1.5, true, false, null, ['x']];
foreach ($values as $v) {
    $send('POST', 'called', ['name' => $v]);
    $send('POST', 'sent', ['name' => $v]);
    $send('POST', 'checked', ['name' => $v, 'berth' => 3]);
    $send('POST', 'helped', ['name' => $v, 'grade' => 0]);
    $send('POST', 'dismiss', ['name' => $v]);
    $send('POST', 'latesent/1', ['name' => $v]);
}
foreach (['3', '03', '3x', ' 3', '3.0', '', 'x', 3, 3.0, 3.5, true, false, null] as $v) { $send('POST', 'berthed', ['berth' => $v]); $send('POST', 'grade/1', ['grade' => $v]); $send('POST', 'boats', ['name' => 'n', 'berth' => $v]); }
foreach (['called', 'sent', 'berthed'] as $x) { $send('POST', $x, []); }
foreach (['ana', 'ANA', 'ana ', 'bo', 'ş', '5'] as $n) { foreach ([0, 2, 7] as $g) { $send('POST', 'firsthand/1', ['name' => $n, 'grade' => $g]); $send('POST', 'sethand/1', ['name' => $n, 'grade' => $g]); $send('POST', 'helped', ['name' => $n, 'grade' => $g]); $send('POST', 'firstwhole/1', ['name' => $n, 'grade' => $g]); $send('POST', 'setwhole/1', ['name' => $n, 'grade' => $g]); $send('POST', 'helpedrows', ['name' => $n, 'grade' => $g]); } $send('POST', 'dismiss', ['name' => $n]); $send('POST', 'gradelater', ['name' => $n, 'grade' => 8]); }
foreach ([1, 2, 5, 9] as $id) { foreach (['raise', 'swap', 'late'] as $x) { $send('POST', "$x/$id", []); } foreach ([1, 2, 3] as $q) { $send('POST', "visit/$id", ['quay' => $q]); $send('POST', "skip/$id", ['quay' => $q]); } }
foreach ([['alpha', 3], ['Alpha', 3], ['alpha', 8], [str_repeat('ş', 40), 1], [str_repeat('a', 41), 1], ['x', 2147483647], ['x', 2147483648], ['x', -5]] as [$n, $b]) { $send('PUT', 'boats/1', ['name' => $n, 'berth' => $b]); $send('POST', 'boats', ['name' => $n, 'berth' => $b]); }
foreach (['alpha', 'ALPHA', 'Alpha ', 'cafe', 'gone', '5', '5 oars', 'none', "a'b", 5, 0, 7, 1.5, true, false, ['alpha']] as $v) { $send('POST', 'newname', ['name' => $v]); foreach ([1, 4, 5] as $id) { $send('POST', "rename/$id", ['name' => $v]); } }
foreach (['1', '01', '1x', '3', '', 'x', 1, 3, 1.5, true] as $v) { $send('POST', 'newname', ['name' => 'free', 'quay' => $v]); $send('POST', 'newberth', ['berth' => $v]); }
foreach (['north', 'NORTH ', 'west', 1, 0] as $v) { $send('POST', 'newberth', ['berth' => 50, 'label' => $v]); }
foreach ([[], ['alpha'], ['alpha', 'ALPHA'], ['alpha', 'alpha'], ['alpha', 'cafe'], ['alpha', 'west'], [5], [5, 'alpha'], ['gone']] as $v) { $send('POST', 'allnamed', ['names' => $v]); }
foreach ([[1], [1, 2], [1, 1], ['1', 1], ['2x'], [3], [1, 3]] as $v) { $send('POST', 'allnamed', ['quays' => $v]); }
foreach ([[], ['alpha', 'cafe'], ['ALPHA'], [5], [0], ['5'], [true], [null, 'alpha'], [1.5], [['a']], 'alpha', null] as $v) { $send('POST', 'listed', ['names' => $v]); }
foreach (['2024-01-02', '2024-01-02 03:04:06', '2024-01-02T03:04:06Z', 'x', '', 20240102, null] as $v) { $send('POST', 'since', ['from' => $v]); }
foreach (['9.99', '9.990', 9.99, 10, '10', 'x', 0, null, true] as $v) { $send('POST', 'priced', ['price' => $v, 'rate' => -1, 'day' => '1999-01-01']); }
foreach (['0.1', 0.1, 0.30000000000000004, 1e20, '1e20', 0.3] as $v) { $send('POST', 'priced', ['price' => -1, 'rate' => $v, 'day' => '1999-01-01']); }
foreach (['2024-02-29', '2024-02-29 00:00:00', '29.02.2024', 20240229] as $v) { $send('POST', 'priced', ['price' => -1, 'rate' => -1, 'day' => $v]); }
foreach (['first', 'one', 'all', 'some', 'names', 'kinds'] as $way) { foreach (['x', 'X ', 'y', 'none'] as $tag) { $send('GET', "guests/$way/".rawurlencode($tag)); } }
foreach (['seat', 'move'] as $x) { foreach (['x', 'X', 'y', 'new'] as $tag) { foreach (['sail', 'row'] as $kind) { $send('POST', "guests/$x", ['tag' => $tag, 'kind' => $kind]); } } }
foreach (['x', 'X ', 'none', '0', 0, 5, 1.5, true, false, null] as $tag) { foreach (['tagged/select', 'tagged/delete', 'tagged/update', 'guests/leave', 'kept/leave', 'kept/given', 'kept/sent'] as $path) { $send('POST', $path, ['tag' => $tag]); } }

foreach ([1, 2, 3, 4] as $id) { foreach (['ana', 0, 5, false, null] as $n) { $send('POST', "tagged/crew/$id", ['name' => $n]); } }
foreach ([0, 5, false, 'BETA', '0', null] as $n) { $send('POST', 'tagged/strike', ['name' => $n]); }
// The first of them binds a number, for a target that keeps its statements.
foreach ([6, 3, 2, 4, 1] as $id) { foreach ([0, 'red', 'beta', 5, 7, false, null] as $n) { $send('POST', "tagged/flag/$id", ['note' => $n]); $send('POST', "tagged/unflag/$id", ['note' => $n]); } }
foreach ([['a', 'b'], ['x', ['alpha']], [[['ALPHA']]], [['name' => 'cafe']], [[], ['a', 'b']]] as $v) { $send('POST', 'listed', ['names' => $v]); }
foreach ([1.5, true, [5.0], [true, 1], [1.5, '1.5'], [false]] as $v) { $send('POST', 'newberth', ['berth' => 50, 'label' => $v]); if (is_array($v)) { $send('POST', 'allnamed', ['names' => $v]); } }
foreach (['2024-01-02', 'y', '2024-01-03', '20240102', '0'] as $v) { $send('POST', 'since', ['from' => $v]); }
foreach ([2.5, '3', 'x'] as $rate) { $send('POST', 'kept/fare', ['rate' => $rate]); }

// A key of text: `moorings` holds one for the text of each value, and names each number matches.
foreach (['0', 0, true, false, null, 1.5, 10.0, 1e25, 5, '5', '05', 'abc', 'ABC', 'abc ', '', 'none', ['0'], ['a' => 1], [], '-'] as $v) {
    $given = $v === '-' ? [] : ['key' => $v];
    foreach (['find', 'count', 'drop'] as $x) { $send('POST', "moored/$x", $given); }
    $token = json_encode($v === '-' ? ['u' => 1] : ['t' => $v], JSON_PRESERVE_ZERO_FRACTION);
    foreach (['claimed', 'here', 'orfail', 'name', 'carried', 'listed', 'strict'] as $x) { $send('POST', "moored/$x", ['token' => $token]); }
}
foreach (['not json', '5', 'null'] as $token) { $send('POST', 'moored/claimed', ['token' => $token]); }
foreach (['0', '1', '01', 'x'] as $id) { $send('GET', "moored/number/$id"); $send('GET', "moored/asked?key=$id"); }
$send('GET', 'moored/asked');

foreach (['unpacked', 'last', 'again'] as $x) { foreach (['ana', '5'] as $v) { $send('POST', "kept/$x", ['name' => $v]); } }

$clean = fn (string $s) => preg_replace_callback('/(\d{4}-\d\d-\d\d)[ T](\d\d:\d\d:\d\d)(\.\d+)?Z?/', fn ($m) => abs(strtotime("$m[1] $m[2] UTC") - time()) < 7200 ? 'NOW' : $m[0], $s);
$r = [];
foreach ($cases as [$m, $path, $type, $b]) {
    $seed();
    $c = curl_init("http://127.0.0.1:$port/api/$path");
    curl_setopt_array($c, [CURLOPT_CUSTOMREQUEST => $m, CURLOPT_RETURNTRANSFER => true, CURLOPT_TIMEOUT => 20, CURLOPT_PROXY => '', CURLOPT_HTTPHEADER => ['Accept: application/json', "Content-Type: $type", 'Expect:', 'Host: localhost']] + ($m === 'GET' ? [] : [CURLOPT_POSTFIELDS => $b]));
    $a = (string) curl_exec($c);
    $code = curl_getinfo($c, CURLINFO_RESPONSE_CODE);
    $rows = [];
    foreach (array_keys($tables) as $t) { $rows[$t] = array_map(fn ($x) => json_encode($x, JSON_UNESCAPED_UNICODE), $d->query("SELECT * FROM `$t` ORDER BY id")->fetchAll(PDO::FETCH_NUM)); }
    $r[] = ['case' => "$m $path $b", 'code' => $code, 'body' => $clean($a), 'rows' => $clean(json_encode($rows, JSON_UNESCAPED_UNICODE))];
}
file_put_contents($out, json_encode($r, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE));
echo count($r), " cases\n";
