<?php
// ask.php <port> <dsn> <out>: every request over the same rows; the answers and what the table holds after each.
// ASK_REPORTING is the DSN of the second connection's database. ASK_PART=late asks for late times alone.
// The rows hold values Eloquent finds equal to the ones sent, written in another way.
[$_, $port, $dsn, $out] = $argv;
$d = new PDO($dsn, getenv('ASK_USER') ?: null, getenv('ASK_PASSWORD') ?: null, [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_TIMEOUT => 10]);
$reporting = new PDO(getenv('ASK_REPORTING'), getenv('ASK_USER') ?: null, getenv('ASK_PASSWORD') ?: null, [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_TIMEOUT => 10]);
$pg = str_starts_with($dsn, 'pgsql');
$b = fn (?int $n) => $n === null ? 'NULL' : ($pg ? ($n ? 'true' : 'false') : $n);
// The columns each update names: Eloquent writes the ones that changed, so what another request
// wrote to the rest since the model was read stays.
$d->exec('CREATE TABLE marks (written VARCHAR(20))');
foreach (['name', 'active', 'spare', 'payload', 'lit_at', 'updated_at'] as $c) {
    if ($pg) {
        $d->exec("CREATE FUNCTION mark_$c() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN INSERT INTO marks VALUES (''$c''); RETURN NULL; END'");
        $d->exec("CREATE TRIGGER mark_$c AFTER UPDATE OF $c ON lanterns FOR EACH ROW EXECUTE FUNCTION mark_$c()");
    } else {
        $d->exec("CREATE TRIGGER mark_$c AFTER UPDATE OF $c ON lanterns BEGIN INSERT INTO marks VALUES ('$c'); END");
    }
}
$seed = function () use ($d, $b, $pg, $reporting) {
    $reporting->exec('DELETE FROM lanterns');
    $reporting->exec("INSERT INTO lanterns (id, name) VALUES (1, 'a'), (2, 'far')");
    if ($pg) {
        $reporting->query("SELECT setval('lanterns_id_seq', 4)")->fetchAll();
    }
    foreach (['tags', 'crates', 'shelves', 'lanterns'] as $t) {
        $d->exec("DELETE FROM $t");
    }
    $d->exec('DELETE FROM ropes');
    $d->exec('DELETE FROM moorings');
    $d->exec("INSERT INTO moorings (id, name) VALUES (1, 'a'), (2, 'a'), (3, 'b')");
    $d->exec("INSERT INTO ropes (id, mooring_id, name) VALUES (1, 1, 'a'), (2, 1, 'a'), (3, 1, 'b'), (4, 3, 'c')");
    $d->exec('DELETE FROM marks');
    $d->exec('DELETE FROM keepers');
    $d->exec('DELETE FROM leases');
    $d->exec('DELETE FROM posters');
    $d->exec('DELETE FROM badges');
    $d->exec("INSERT INTO posters (id, slug, code) VALUES (2, 'a', 'A7'), (3, 'b', '0'), (4, 'c', '')");
    $d->exec("INSERT INTO badges (code, slug) VALUES ('B1', 'a'), ('B2', 'b')");
    $d->exec("INSERT INTO leases (id, name, until) VALUES (1, 'a', '9999-12-31'), (2, 'b', '2026-03-29'), (3, 'c', NULL)");
    $d->exec("INSERT INTO keepers (id, name) VALUES ('ada', 'a'), ('7', 'b')");
    $d->exec("INSERT INTO lanterns (id, name, active, spare, payload, lit_at) VALUES (1,'a',{$b(1)},{$b(0)},'{\"a\":1,\"b\":[]}','2026-01-02 03:04:05'),(2,'b',{$b(2)},{$b(5)},'{ \"a\" : 1, \"b\" : [ ] }','2026-01-02 03:04:05.500000'),(3,'c',{$b(-1)},{$b(null)},NULL,NULL),(4,'d',{$b(0)},{$b(-3)},'[1,  2]','2026-01-02 03:04:05.000001')");
    $d->exec("INSERT INTO crates (id, name, deleted_at) VALUES (1, 'a', NULL), (2, 'b', '2026-01-02 03:04:05')");
    $d->exec("INSERT INTO shelves (id, name, open) VALUES (1, 'a', {$b(1)}), (2, 'b', {$b(0)})");
    $d->exec("INSERT INTO tags (id, lantern_id, keeper_id, crate_id, shelf_id, type) VALUES (1, 1, 'ada', 1, 1, 'a'), (2, 9, 'Ada', 2, 2, NULL), (3, 4, 'gone', 1, 1, 'ş')");
    if ($pg) {
        $d->query("SELECT setval('lanterns_id_seq', 4)")->fetchAll();
    }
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
foreach ([1, 2, 3, 4] as $id) {
    $same = ['', 'a', 'b', 'c', 'd'][$id];
    foreach (['new', $same] as $name) {
        $cases[] = ['PUT', "lanterns/$id/name", ['name' => $name]];
    }
    $cases[] = ['PUT', "lanterns/$id/spare", ['other' => 1]];
    foreach ([true, false] as $on) {
        $cases[] = ['PUT', "lanterns/$id/spare", ['spare' => $on]];
        $cases[] = ['POST', "lanterns/$id/active", ['active' => $on]];
        $cases[] = ['POST', 'lanterns/lit', ['name' => $same, 'active' => $on]];
    }
}
foreach (['ada', '7'] as $id) {
    foreach (['a', 'b', 'new'] as $name) {
        foreach ([[], ['id' => $id], ['id' => 'eve']] as $key) {
            $cases[] = ['PUT', "keepers/$id", $key + ['name' => $name]];
        }
        $cases[] = ['POST', "keepers/$id/name", ['name' => $name]];
    }
}
// A value of decoded JSON given to a `string` parameter.
foreach (['a', '5', '', 5, 0, -7, 1.5, 10.0, 1e25, 0.1, true, false, null, ['a'], []] as $name) {
    foreach (['loose', 'loose/returned', 'loose/returnedOrNull', 'strict', 'strict/returned', 'strict/returnedOrNull'] as $x) { $cases[] = ['POST', $x, ['sent' => json_encode(['name' => $name], JSON_PRESERVE_ZERO_FRACTION)]]; }
}
// What Laravel answers in another way since 13.50.
foreach (['1/bound', '9/bound', 'x/bound', '1/found', '9/found', 'a/first', 'gone/first', '1/caught', '9/caught'] as $path) {
    $cases[] = ['GET', "releases/$path", null];
}
$cases[] = ['GET', 'told/1', null];
$cases[] = ['GET', 'told/9', null];
foreach ([['one', 'two'], ['long', ['x'], 'longer'], [['x'], 'long', [], ['y' => 'z'], 5], ['a' => 'long', 'b' => ['x'], 'c' => null]] as $words) {
    $cases[] = ['POST', 'releases/words', ['words' => $words]];
    $cases[] = ['POST', 'releases/lists', ['words' => $words]];
}
foreach (['2026-01-02', '2026-01-03'] as $to) {
    $cases[] = ['POST', 'releases/days', ['days' => [['from' => '2026-01-02', 'to' => $to]]]];
}
// The last day a date column is given: what an application writes for "never".
$cases[] = ['GET', 'leases', null];
foreach ([1, 2, 3] as $id) {
    foreach (['9999-12-31', '9999-12-30', '2026-03-29', '2026-03-29 12:00:00', null] as $until) {
        $cases[] = ['PUT', "leases/$id", ['name' => 'a', 'until' => $until]];
    }
}
foreach (['lantern', 'keeper', 'crate', 'match', 'parent', 'holder', 'shelf'] as $to) {
    $cases[] = ['GET', "tags/$to", null];
    foreach ([1, 2, 3] as $id) {
        $cases[] = ['GET', "tags/$id/$to", null];
        $cases[] = ['GET', "tags/$id/$to/loaded", null];
    }
}
// Pages that read through a null, guarded or not.
foreach ([1, 2, 3] as $id) {
    foreach (['name', 'held', 'text', 'begun', 'asked', 'chosen', 'guarded', 'key', 'keyOr', 'optional', 'safe', 'either', 'known', 'block', 'bare', 'bareBlock', 'since', 'sinceCut', 'deepOr', 'sinceSafe'] as $page) {
        $cases[] = ['GET', "tags/$id/page/$page", null];
    }
    $cases[] = ['GET', "tags/$id/read", null];
    foreach (['lit', 'litSafe', 'litIso', 'litIsoSafe'] as $page) {
        $cases[] = ['GET', "lanterns/$id/page/$page", null];
    }
    $cases[] = ['GET', "lanterns/$id/read", null];
    $cases[] = ['GET', "lanterns/$id/iso", null];
}
foreach (['each', 'eachSafe', 'eachShelf'] as $page) {
    $cases[] = ['GET', "page/$page", null];
}
foreach (['first', 'firstSafe', 'firstAsked'] as $page) {
    $cases[] = ['GET', "page/$page/a", null];
    $cases[] = ['GET', "page/$page/gone", null];
}
// A model whose connection has no name reads the current one.
foreach (['absent', 'nothing', 'empty', 'missing', 'blank', 'on', 'find'] as $name) {
    $cases[] = ['GET', "berths/$name", null];
}
// Calls with an argument that changes the answer; a header of theirs is part of it.
foreach ([
    'present', 'absent', 'absentAlone', 'absentFile', 'under', 'nothing', 'item', 'pastItems', 'items', 'branch',
    'computed', 'named', 'fromEnv', 'count', 'countDeep', 'sizeDeep', 'encode', 'encodeDepth', 'decode',
    'decodeDepth', 'decodeFlags', 'keys', 'flags', 'plainResponse', 'headersResponse', 'listedResponse',
    'reorderedResponse', 'jsonResponse', 'jsonHeadersResponse', 'jsonOptionsResponse', 'jsonReorderedResponse',
    'emptyResponse', 'emptyStatusResponse', 'emptyHeadersResponse', 'awayResponse', 'awayHeadersResponse',
    'awaySecureResponse', 'toHeadersResponse', 'pageResponse', 'pageMergedResponse',
] as $call) {
    $cases[] = ['GET', "arguments/$call", null];
}
// Arguments with a name of their own, or one more than PHP reads.
foreach (['letter', 'letterMore', 'letterNamed', 'random', 'randomNamed', 'load', 'loadUnknown', 'loadNamed', 'withNamed', 'attribute', 'attributeNamed', 'map', 'mapNamed', 'take', 'takeNamed', 'takeOther', 'getNamed', 'nullNamed', 'updateNamed'] as $call) {
    $cases[] = ['GET', "given/$call", null];
}
// The row a `unique` rule leaves out, by its key or by another column.
foreach ([2, 3, 4] as $id) {
    foreach (['a', 'b', 'c', 'new'] as $slug) {
        foreach (['key', 'keyNamed', 'code', 'value'] as $by) {
            $cases[] = ['PUT', "posters/$id/$by", ['slug' => $slug]];
        }
    }
}
foreach (['B1', 'B2'] as $id) {
    foreach (['a', 'b', 'new'] as $slug) {
        $cases[] = ['PUT', "badges/$id", ['slug' => $slug]];
    }
}
// An application's rule with the name of a framework's runs for a field that isn't sent.
foreach (['words', 'words/listed', 'words/chosen', 'words/written'] as $path) {
    foreach ([[], ['word' => 'open'], ['word' => 'shut'], ['word' => ''], ['word' => 'a'], ['word' => 'b'], ['word' => 'c']] as $body) {
        $cases[] = ['POST', $path, $body];
    }
}
foreach (['posters/active', 'posters/coded', 'posters/2/shown', 'posters/2/cast', 'posters/2/fromTrait', 'posters/2/shownRow', 'items/overwritten', 'items/continued', 'items/twice', 'items/numbered', 'moved/from/here'] as $path) {
    $cases[] = ['GET', $path, null];
}
// The right side of a choice, which PHP comes to only when the left doesn't answer.
foreach (['inputFinds', 'inputWrites', 'inputCalls', 'queryFinds', 'queryCalls', 'chained', 'assigned', 'keyFinds', 'keyCalls', 'shortFinds', 'shortCalls', 'shortHeader', 'branch', 'either', 'both', 'matched', 'given', 'stopped', 'plain'] as $side) {
    foreach (['', '?v=0', '?v=x', '?v=', '?w=y'] as $sent) {
        $cases[] = ['GET', "right/$side$sent", null];
    }
}
foreach ([1, 2, 3, 4] as $id) {
    $cases[] = ['GET', "lanterns/$id/right", null];
}
// What nothing in the action says: a setting of the model, a key put together, a macro.
foreach (['ownNames', 'ownNamesToo', 'snakeNames', 'given', 'givenOr', 'givenAbsent', 'givenName', 'givenDriver', 'givenMerged', 'givenNothing', 'givenFile', 'driver', 'booted', 'kept', 'joined', 'part', 'file', 'under', 'underAbsent', 'queryMacro', 'staticMacro', 'ownMethod', 'eachHeld', 'eachHeldSafe'] as $call) {
    $cases[] = ['GET', "silent/$call", null];
}
// A loop over null, a text or a row: PHP fails, or walks what the object shows.
foreach ([1, 3] as $id) {
    foreach (['eachNothing', 'eachKeyed', 'eachElse', 'eachText', 'eachInCode'] as $call) {
        $cases[] = ['GET', "lanterns/$id/silent/$call", null];
    }
}
foreach ([1, 2] as $id) {
    foreach (['eachRow', 'givenRow', 'givenModel', 'givenThrough', 'givenPart', 'givenCode'] as $call) {
        $cases[] = ['GET', "tags/$id/silent/$call", null];
    }
}
foreach (['givenItem', 'givenItemHere', 'givenList', 'givenListThrough', 'givenListPart'] as $call) {
    $cases[] = ['GET', "silent/$call", null];
}
foreach ([1, 3] as $id) {
    $cases[] = ['GET', "lanterns/$id/silent/givenColumn", null];
}
// A time past the last one of year 9999 in every zone: read, shown, kept and sent.
$late = "UPDATE lanterns SET lit_at = '9999-12-31 23:59:59' WHERE id = 1";
$lates = [];
foreach (['lanterns', 'lanterns/1/page/lit', 'lanterns/1/page/litIso', 'lanterns/1/read', 'lanterns/1/iso'] as $path) {
    $lates[] = ['GET', $path, null, $late];
}
$lates[] = ['PUT', 'lanterns/1/name', ['name' => 'new'], $late];
array_push($cases, ...$lates);
foreach (['9999-12-31 23:59:59', '9999-12-31 21:59:59', '9999-12-30 21:59:59', '9999-12-30 22:00:01', '9999-12-30 23:00:01'] as $at) {
    $cases[] = ['PUT', 'lanterns/1', ['name' => 'a', 'lit_at' => $at]];
}
// Written a moment ago: the time of the update may be the one the row has.
foreach (['ada', '7'] as $id) {
    foreach (['new', 'a', 'b'] as $name) {
        $cases[] = ['POST', "keepers/$id/name", ['name' => $name], fn () => "UPDATE keepers SET created_at = '2026-01-02 03:04:05', updated_at = '".gmdate('Y-m-d H:i:s')."'"];
    }
}
// The second connection of config/database.php, which has rows of its own.
foreach (['', '/on', '/sqlite', '/pgsql', '/loaded', '/1/shown', '/9/shown', '/2/bound'] as $path) {
    $cases[] = ['GET', "tides$path", null];
}
foreach (['tides/here', 'tides/change', 'tides/both', 'tides/read', 'tides/together', 'tides/made', 'tides/service', 'tides/serviceWrites', 'tides/free', 'lanterns/1/tides'] as $path) {
    foreach (['a', 'b', 'far'] as $name) {
        $cases[] = ['POST', $path, ['name' => $name]];
    }
}
// How many rows a mass write wrote: a trigger's and a foreign key's aren't its own.
foreach (['moorings/gone', 'moorings/ropes', 'moorings/both'] as $path) {
    foreach (['a', 'b', 'far'] as $name) {
        $cases[] = ['POST', $path, ['name' => $name]];
    }
}
$central = array_map(fn ($name) => ['POST', 'coves', ['name' => $name]], ['a', 'far']);
array_push($cases, ...$central);
foreach ([2, 4] as $id) {
    $cases[] = ['POST', 'tides/listed', ['id' => $id]];
}
// An application whose exception handler isn't translated: the late times, a row without one, an
// action that fails in PHP, and the central connection, whose name the generated one isn't given.
if (getenv('ASK_PART') === 'late') {
    $cases = [['GET', 'lanterns', null], ['GET', 'lanterns/2/iso', null], ['GET', 'lanterns/3/iso', null], ...$lates, ...$central];
}
$clean = fn (string $s) => preg_replace_callback('/(\d{4}-\d\d-\d\d)[ T](\d\d:\d\d:\d\d)(\.\d+)?Z?/', fn ($m) => abs(strtotime("$m[1] $m[2] UTC") - time()) < 7200 ? 'NOW' : $m[0], $s);
$r = [];
$rows = function () use ($d, $reporting) {
    $rows = array_map(fn ($x) => json_encode(array_map(fn ($v, $i) => $v === null ? null : ($i === 0 && $v > 4 ? 'next' : (is_bool($v) ? (int) $v : (string) $v)), $x, array_keys($x))), $d->query('SELECT * FROM lanterns ORDER BY id')->fetchAll(PDO::FETCH_NUM));
    foreach (['keepers', 'leases', 'moorings', 'ropes'] as $table) {
        foreach ($d->query("SELECT * FROM $table ORDER BY id")->fetchAll(PDO::FETCH_NUM) as $x) {
            $rows[] = json_encode($x);
        }
    }
    foreach ($reporting->query('SELECT name FROM lanterns ORDER BY id')->fetchAll(PDO::FETCH_COLUMN) as $name) {
        $rows[] = "reporting: $name";
    }

    return $rows;
};
foreach ($cases as $case) {
    [$m, $path, $body] = $case;
    $seed();
    if ($first = $case[3] ?? null) {
        $d->exec(is_string($first) ? $first : $first());
        $d->exec('DELETE FROM marks');
    }
    $held = $rows();
    $text = $body === null ? '' : json_encode($body);
    $c = curl_init("http://127.0.0.1:$port/api/$path");
    curl_setopt_array($c, [CURLOPT_CUSTOMREQUEST => $m, CURLOPT_RETURNTRANSFER => true, CURLOPT_TIMEOUT => 20, CURLOPT_PROXY => '', CURLOPT_HTTPHEADER => ['Accept: application/json', 'Content-Type: application/json', 'Expect:']] + ($m === 'GET' ? [] : [CURLOPT_POSTFIELDS => $text]));
    $sent = '';
    curl_setopt($c, CURLOPT_HEADERFUNCTION, function ($c, $line) use (&$sent) {
        if (preg_match('/^(X-Probe|Location): *(.*?)\r?\n/i', $line, $m)) {
            $sent .= "\n".strtolower($m[1]).": $m[2]";
        }

        return strlen($line);
    });
    $a = (string) curl_exec($c);
    $a = str_replace("http://127.0.0.1:$port", 'http://here', $a.$sent);
    $code = curl_getinfo($c, CURLINFO_RESPONSE_CODE);
    // A row made by the request has the next id, whatever the requests before it made.
    $a = preg_replace('/"id":([5-9]|\d\d+)/', '"id":"next"', $a);
    $after = $rows();
    $marks = $d->query('SELECT written FROM marks ORDER BY written')->fetchAll(PDO::FETCH_COLUMN);
    if ($marks) {
        $after[] = 'written: '.implode(', ', $marks);
    }
    $r[] = ['case' => "$m $path $text", 'code' => $code, 'body' => $clean($a), 'rows' => $clean(json_encode($after)), 'held' => $clean(json_encode($held))];
}
file_put_contents($out, json_encode($r, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES));
echo count($r), " cases\n";
