<?php

declare(strict_types=1);

// One visitor through the connector, with the routes shared out between PHP and the generated programs: the
// same user on every page whoever answers it, a flash and a CSRF token of one shown and taken by another, out
// everywhere after the logout, PHP's 503 from every program while `php artisan down` holds, and no answer from PHP
// for a program that is down. run.sh starts the servers.
//
//   php fronts.php --layout=<name> --table=<routes.json> --owners=<the owners there must be, sorted>
//     --connector=<port> --php=<port> --log=<the connector's log> --php-log=<the PHP server's log>
//     --program=<name>:<port>:<pid>..

$options = getopt('', ['layout:', 'table:', 'owners:', 'connector:', 'php:', 'log:', 'php-log:', 'program:', 'app:']);
$layout = $options['layout'];
$connector = (int) $options['connector'];
$php = (int) $options['php'];

$done = 0;
$failed = 0;
$check = function (bool $same, string $what) use (&$done, &$failed, $layout): void {
    if ($same) {
        $done++;
    } else {
        $failed++;
        echo "FAIL $layout: $what\n";
    }
};

$owners = [];
$looks = [];
foreach (json_decode(file_get_contents($options['table']), true, flags: JSON_THROW_ON_ERROR)['routes'] as $route) {
    foreach ($route['methods'] as $method) {
        $owners["$method /".ltrim($route['uri'], '/')] = $route['owner'];
        $looks["$method /".ltrim($route['uri'], '/')] = $route['input'] ?? false;
    }
}

/** What was written to a log since. */
$since = function (string $log, int $from): string {
    usleep(30_000);

    return (string) file_get_contents($log, offset: $from);
};
$size = function (string $log): int {
    clearstatcache();

    return filesize($log);
};

// A browser is a curl handle: it keeps the cookies of every program, and http://localhost is the connector or
// PHP itself, by the port.
$browser = function (): CurlHandle {
    $curl = curl_init();
    curl_setopt_array($curl, [CURLOPT_RETURNTRANSFER => true, CURLOPT_HEADER => true, CURLOPT_COOKIEFILE => '', CURLOPT_TIMEOUT => 30, CURLOPT_PROXY => '', CURLOPT_FRESH_CONNECT => true]);

    return $curl;
};
// The headers of the last answer.
$head = '';
/** @return array{status: int, location: string, body: string} */
$ask = function (CurlHandle $curl, int $port, string $page, array|string|null $form = null, bool $json = false, array $headers = []) use (&$head): array {
    curl_setopt_array($curl, [
        CURLOPT_URL => "http://localhost$page",
        CURLOPT_CONNECT_TO => ["localhost:80:127.0.0.1:$port"],
        CURLOPT_HTTPHEADER => ['User-Agent: lodge', 'Expect:', 'Accept: '.($json ? 'application/json' : 'text/html'), 'Referer: http://localhost/board', ...array_diff($headers, ['multipart'])],
        CURLOPT_HTTPGET => true,
    ]);
    if ($form !== null) {
        curl_setopt($curl, CURLOPT_POSTFIELDS, is_string($form) || in_array('multipart', $headers, true) ? $form : http_build_query($form));
    }
    $answer = curl_exec($curl);
    if ($answer === false) {
        fwrite(STDERR, "$port$page: ".curl_error($curl)."\n");
        exit(2);
    }
    $size = curl_getinfo($curl, CURLINFO_HEADER_SIZE);
    $head = substr($answer, 0, $size);
    preg_match('/^location: (.*?)\r$/im', substr($answer, 0, $size), $location);

    return ['status' => curl_getinfo($curl, CURLINFO_RESPONSE_CODE), 'location' => $location[1] ?? '', 'body' => substr($answer, $size)];
};
$seen = [];
// Asks the connector, whose log says who got the request: `$owner`, or the one the table names, and no one
// else but PHP where the program sent it on for a flash.
$through = function (CurlHandle $curl, string $page, array|string|null $form = null, bool $json = false, array $headers = [], ?string $owner = null) use ($ask, $connector, $options, $owners, $since, $size, $check, &$seen): array {
    $from = $size($options['log']);
    $answer = $ask($curl, $connector, $page, $form, $json, $headers);
    $lines = array_map(fn (string $line) => json_decode($line, true), array_filter(explode("\n", $since($options['log'], $from))));
    $routed = array_values(array_filter($lines, fn (?array $line) => ($line['msg'] ?? '') === 'routed'));
    $what = ($form === null ? 'GET' : 'POST')." $page";
    $owner ??= $owners[$what] ?? 'nobody';
    $check(count($routed) === 1 && $routed[0]['owner'] === $owner, "$what: it is $owner's, the connector ".json_encode($routed));
    $seen[$owner] = true;

    return $answer;
};
$short = fn (array $a) => "{$a['status']} {$a['location']} ".substr($a['body'], 0, 600);
$token = function (array $answer): string {
    preg_match('/name="_token" value="([A-Za-z0-9]{40})"/', $answer['body'], $found);

    return $found[1] ?? '';
};

// In.
$visitor = $browser();
$guest = $through($visitor, '/desk');
$check($guest['status'] === 302 && $guest['location'] === 'http://localhost/login', "a guest's /desk: {$short($guest)}");
$credentials = ['email' => 'ada@example.com', 'password' => 'password'];
$door = $through($visitor, '/login');
$forged = $through($visitor, '/login', ['_token' => 'forged'] + $credentials);
$check($forged['status'] === 419, "a login without the token: {$short($forged)}");
$in = $through($visitor, '/login', ['_token' => $token($door)] + $credentials);
$check($in['status'] === 302 && $in['location'] === 'http://localhost/desk', "the login, with the page's token: {$short($in)}");

// Every page knows the same user, as PHP does.
foreach ([['/', 200], ['/login', 302], ['/desk', 200], ['/me', 200], ['/verify', 200], ['/keys', 200], ['/board', 200]] as [$page, $status]) {
    $got = $through($visitor, $page, null, $page === '/me');
    $want = $ask($visitor, $php, $page, null, $page === '/me');
    $check($got['status'] === $status && $got === $want, "$page: {$short($got)}, PHP {$short($want)}");
}
$me = $through($visitor, '/me', null, true);
$check((json_decode($me['body'], true)['name'] ?? '') === 'Ada "the keys" Night', "/me: {$short($me)}");

// A form of one program, the page after it of another: what the form left shows once, there or in PHP.
$forms = [
    ['/board', ['title' => 'Bread'], 'Pinned: Bread'],
    ['/board', ['title' => ''], 'The title field is required.'],
    ['/board/full', ['title' => 'Wood'], 'The board is full.'],
    ['/board/turn', [], 'Pinned: Turned over'],
];
foreach ($forms as [$to, $fields, $shown]) {
    foreach (['the connector', 'PHP'] as $reader) {
        $what = "POST $to, then $reader's /board";
        $page = $through($visitor, '/board');
        $sent = $through($visitor, $to, ['_token' => $token($page)] + $fields);
        $check($sent['status'] === 302 && $sent['location'] === 'http://localhost/board', "$what: {$short($sent)}");
        $first = $reader === 'PHP' ? $ask($visitor, $php, '/board') : $through($visitor, '/board');
        $check($first['status'] === 200 && str_contains($first['body'], $shown), "$what doesn't show it: {$short($first)}");
        $again = $through($visitor, '/board');
        $check($again['status'] === 200 && ! str_contains($again['body'], $shown), "$what shows it twice: {$short($again)}");
    }
    $refused = $through($visitor, $to, ['_token' => 'forged'] + $fields);
    $check($refused['status'] === 419, "POST $to without the token: {$short($refused)}");
}

// Input only PHP can judge: PHP answers, once, whoever saw it first. The program sends back a form it doesn't
// read whole; one the connector doesn't hold, and a multipart form, don't get to the program.
if ($looks['POST /board'] ?? false) {
    $forwards = function (int $from) use ($since, $options): int {
        $lines = $since($options['php-log'], $from);

        return max(substr_count($lines, ' POST /_cognate-bridge/forward'), substr_count($lines, ' [POST] URI: /_cognate-bridge/forward'));
    };
    foreach ([
        'a form over 1 MiB' => [1_200_000, [], true, null],
        // Its `_method` can't be read, so its route isn't known.
        'a form the connector does not hold' => [1_800_000, [], false, 'php'],
        'a multipart form' => [0, ['multipart'], false, null],
    ] as $case => [$pad, $headers, $rerouted, $owner]) {
        foreach (['Bread' => 'Pinned: Bread', '' => 'The title field is required.'] as $title => $shown) {
            $what = "$case, title '$title'";
            $fields = ['_token' => $token($through($visitor, '/board')), 'title' => $title, 'password' => str_repeat('x', $pad)];
            [$from, $log] = [$size($options['php-log']), $size($options['log'])];
            $sent = $through($visitor, '/board', $fields, false, $headers, $owner);
            $asked = $forwards($from);
            $back = substr_count($since($options['log'], $log), '"msg":"rerouted"');
            $check($sent['status'] === 302 && $sent['location'] === 'http://localhost/board', "$what: {$short($sent)}");
            $check($asked === 1 && $back === ($rerouted ? 1 : 0), "$what: PHP asked $asked times, sent back $back times");
            $first = $through($visitor, '/board');
            $again = $through($visitor, '/board');
            $check(str_contains($first['body'], $shown) && ! str_contains($again['body'], $shown), "$what: the board shows it ".substr_count($first['body'], $shown).' and '.substr_count($again['body'], $shown).' times');
        }
    }
    foreach (['{', '{"title": "Bread"', "{\"title\": \"\xFF\"}"] as $body) {
        $from = $size($options['php-log']);
        $refused = $through($visitor, '/board', $body, true, ['Content-Type: application/json']);
        // The connector asks PHP's health every two seconds, whatever is requested.
        preg_match_all('~(?:\[[A-Z]+\] URI: | [A-Z]+ )(/\S*)~', $since($options['php-log'], $from), $requests);
        $asked = implode(' ', array_diff($requests[1], ['/_cognate-bridge/health']));
        $check($refused['status'] === 400 && $asked === '', "a body that isn't JSON: {$short($refused)}, PHP was asked $asked");
    }
}

// A program that sends a request back has its answer at once, and the connector may still send the body:
// it gets the answer whole, however slowly it sends.
/** @return array{string, string} the status with the reason of the directive, and the whole answer */
$slowly = function (int $port, string $method, string $page, string $body) use ($visitor): array {
    $curl = curl_init();
    foreach (curl_getinfo($visitor, CURLINFO_COOKIELIST) as $cookie) {
        curl_setopt($curl, CURLOPT_COOKIELIST, $cookie);
    }
    $sent = 0;
    curl_setopt_array($curl, [
        CURLOPT_URL => "http://localhost$page",
        CURLOPT_CONNECT_TO => ["localhost:80:127.0.0.1:$port"],
        CURLOPT_PROXY => '',
        CURLOPT_TIMEOUT => 30,
        CURLOPT_RETURNTRANSFER => true,
        CURLOPT_HEADER => true,
        CURLOPT_UPLOAD => true,
        CURLOPT_CUSTOMREQUEST => $method,
        CURLOPT_INFILESIZE => strlen($body),
        CURLOPT_READFUNCTION => function ($curl, $file, int $length) use ($body, &$sent): string {
            usleep(40_000);
            $part = substr($body, $sent, $length);
            $sent += strlen($part);

            return $part;
        },
        CURLOPT_HTTPHEADER => [
            'User-Agent: lodge', 'Expect:', 'Accept: text/html', 'Content-Type: application/x-www-form-urlencoded',
            'X-Cognate-Route: '.($method === 'GET' ? 'GET|HEAD' : $method).' '.ltrim($page, '/'),
            'X-Cognate-Nonce: '.bin2hex(random_bytes(16)), 'X-Cognate-Replayable: 1',
        ],
    ]);
    $answer = curl_exec($curl);
    if ($answer === false) {
        return ['no answer: '.curl_error($curl), ''];
    }
    preg_match('/^x-cognate-directive: (\S+)/im', $answer, $directive);

    return [curl_getinfo($curl, CURLINFO_RESPONSE_CODE).' '.(json_decode(base64_decode(strtr($directive[1] ?? '', '-_', '+/')), true)['reason'] ?? 'answered'), $answer];
};
foreach ((array) $options['program'] as $program) {
    [$name, $port] = explode(':', $program);
    if ($owners['POST /board'] === $name && $looks['POST /board']) {
        $fields = ['_token' => $token($through($visitor, '/board')), 'title' => 'Slow', 'password' => str_repeat('x', 1_200_000)];
        [$back] = $slowly((int) $port, 'POST', '/board', http_build_query($fields));
        $check($back === '409 input', "$name sends back a form that arrives slowly: $back");
    }
    if ($owners['GET /board'] === $name && ! $looks['GET /board']) {
        // PHP tells the program the flash of this page, which shows it itself, once.
        foreach (['no body' => '', 'a body' => 'x', 'a body that arrives slowly' => str_repeat('x', 1_200_000)] as $case => $body) {
            $through($visitor, '/board', ['_token' => $token($through($visitor, '/board')), 'title' => '']);
            [$back, $page] = $slowly((int) $port, 'GET', '/board', $body);
            $check($back === '200 answered' && substr_count($page, 'The title field is required.') === 1, "$name shows PHP's flash on a page with $case: $back ".substr($page, -500));
            $after = $through($visitor, '/board');
            $check($after['status'] === 200 && ! str_contains($after['body'], 'The title field is required.'), "$name, a page with $case, then the page after it: {$short($after)}");
        }
        // What PHP doesn't tell it stays in PHP's session: the program sends the page back, and PHP shows it.
        $cookie = '';
        foreach (curl_getinfo($visitor, CURLINFO_COOKIELIST) as $line) {
            $part = explode("\t", $line);
            $cookie = $part[5] === 'lodge-session' ? $part[6] : $cookie;
        }
        // It prints the password's hash, which goes nowhere.
        $made = proc_open([PHP_BINARY, __DIR__.'/store.php', $options['app'], $cookie, 'unread'], [1 => ['file', '/dev/null', 'w']], $pipes);
        $check(proc_close($made) === 0, 'a value in the session that no program is told');
        foreach (['no body' => '', 'a body that arrives slowly' => str_repeat('x', 1_200_000)] as $case => $body) {
            [$back] = $slowly((int) $port, 'GET', '/board', $body);
            $check($back === '409 flash_pending', "$name sends back a page with $case, for what only PHP can show: $back");
        }
        $first = $through($visitor, '/board');
        $check(str_contains($first['body'], 'Pinned: not flashed'), "the page PHP shows: {$short($first)}");
    }
}

// A client can't name a route, and a program behind the connector answers no one else.
$named = $through($visitor, '/desk', null, false, ['X-Cognate-Route: GET|HEAD /']);
$check($named['status'] === 200 && str_contains($named['body'], 'The desk'), "a client that names a route: {$short($named)}");
$programs = [];
foreach ((array) $options['program'] as $program) {
    [$name, $port, $pid] = explode(':', $program);
    $programs[$name] = [(int) $port, (int) $pid];
    $direct = $ask($visitor, (int) $port, '/desk');
    $check($direct['status'] === 409, "$name asked past the connector: {$short($direct)}");
}

// Out: everywhere.
$out = $through($visitor, '/logout', ['_token' => $token($through($visitor, '/'))]);
$check($out['status'] === 302, "the logout: {$short($out)}");
foreach ([['/desk', 302], ['/verify', 302], ['/keys', 302], ['/board', 302], ['/login', 200]] as [$page, $status]) {
    foreach ([$through($visitor, $page), $ask($visitor, $php, $page)] as $answer) {
        $check($answer['status'] === $status, "$page after the logout: {$short($answer)}");
    }
}
$me = $through($visitor, '/me', null, true);
$check($me['status'] === 401, "/me after the logout: {$short($me)}");
$hall = $through($visitor, '/');
$check(str_contains($hall['body'], 'Welcome, guest.'), "/ after the logout: {$short($hall)}");

$answered = array_keys($seen);
sort($answered);
$check(implode(',', $answered) === $options['owners'], 'answered by '.implode(',', $answered).", not {$options['owners']}");

// `php artisan down`: every program answers as PHP does, through the connector too, whose probes go on finding
// the program there after they find PHP closed.
$artisan = function (string ...$command) use ($options, $check): void {
    $run = proc_open([PHP_BINARY, 'artisan', ...$command], [1 => ['pipe', 'w'], 2 => ['redirect', 1]], $pipes, $options['app']);
    $said = stream_get_contents($pipes[1]);
    $check(proc_close($run) === 0, 'php artisan '.implode(' ', $command).": $said");
};
// Whether the connector finds PHP there, at the latest after 30 seconds.
$finds = function (bool $up) use ($browser, $ask, $connector, $check): void {
    for ($i = 0; $i < 150; $i++) {
        $health = json_decode($ask($browser(), $connector, '/_cognate/health')['body'], true);
        if (($health['apps']['php']['up'] ?? null) === $up) {
            return;
        }
        usleep(200_000);
    }
    $check(false, 'the connector says of PHP: '.json_encode($health));
};
$sent = function () use (&$head): array {
    $found = [];
    foreach (['retry-after', 'refresh', 'cache-control', 'x-cognate-directive'] as $name) {
        $found[$name] = preg_match("/^$name: (.*?)\r$/im", $head, $value) ? $value[1] : null;
    }

    return $found;
};
$artisan('down', '--retry=60', '--refresh=15', '--render=errors::503');
foreach ([false, true] as $noticed) {
    if ($noticed) {
        $finds(false);
    }
    foreach ($programs as $name => [$port]) {
        $pages = array_filter(['/desk', '/me', '/board'], fn (string $page) => $owners["GET $page"] === $name);
        $check($pages !== [], "$name has no page to ask while the app is closed");
        foreach ($pages as $page) {
            foreach ([false, true] as $json) {
                $what = "$name's $page".($json ? ' as JSON' : '').' while the app is closed'.($noticed ? ', PHP found closed' : '');
                $want = $ask($visitor, $php, $page, null, $json);
                $wanted = $sent();
                $got = $through($visitor, $page, null, $json);
                $check($want['status'] === 503 && $wanted['retry-after'] === '60' && $got === $want && $sent() === $wanted, "$what: {$short($got)} ".json_encode($sent()).", PHP {$short($want)} ".json_encode($wanted));
            }
            $past = $ask($visitor, $port, $page);
            $check($past['status'] === 409, "$name's $page past the connector while the app is closed: {$short($past)}");
        }
    }
}
$artisan('up');
$finds(true);
foreach ($programs as $name => $_) {
    $page = $owners['GET /desk'] === $name ? '/desk' : '/board';
    $open = $through($visitor, $page);
    $check($open['status'] === 302, "$page after php artisan up: {$short($open)}");
}

// A program that is down: its routes are 502, PHP isn't asked in its place (a form could run twice), and the
// others' routes go on.
foreach ($programs as $name => [$port, $pid]) {
    $visitor = $browser();
    $in = $ask($visitor, $php, '/login', ['_token' => $token($ask($visitor, $php, '/login'))] + $credentials);
    $check($in['status'] === 302, "the login before $name stops: {$short($in)}");
    $fields = ['_token' => $token($ask($visitor, $php, '/board')), 'title' => 'Twice'];
    exec("kill -9 $pid");
    for ($i = 0; $i < 50 && ($open = @fsockopen('127.0.0.1', $port)) !== false; $i++) {
        fclose($open);
        usleep(100_000);
    }
    $asked = 0;
    foreach (['GET /desk', 'GET /me', 'GET /board', 'POST /board', 'POST /board/full', 'POST /board/turn'] as $route) {
        if (($owners[$route] ?? '') !== $name) {
            continue;
        }
        $asked++;
        [$method, $page] = explode(' ', $route);
        $from = $size($options['php-log']);
        $down = $through($visitor, $page, $method === 'POST' ? $fields : null);
        $forwards = substr_count($since($options['php-log'], $from), '/_cognate-bridge/forward');
        $check($down['status'] === 502 && $forwards === 0, "$route while $name is down: {$down['status']}, $forwards forwards to PHP");
    }
    $check($asked > 0, "no route of $name was asked while it was down");
    $board = $ask($visitor, $php, '/board');
    $check($board['status'] === 200 && ! str_contains($board['body'], 'Pinned'), "a form sent while $name was down ran: {$short($board)}");
    $door = $through($browser(), '/logout', []);
    $check($door['status'] === 419, "PHP's route while $name is down: {$short($door)}");
}

echo "$layout: $done checks passed, $failed failed\n";
exit($failed === 0 ? 0 : 1);
