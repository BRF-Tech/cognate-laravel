<?php

declare(strict_types=1);

// Every state a visitor's login can be in, asked of the PHP app and of the generated programs that share
// its session: the same status, place, kind and body, the same cookies, the same session left behind, and
// no more calls to PHP than the state needs. run.sh starts the servers.
//
//   php cases.php --mode=<name> --auth-session=yes|no --collect=yes|no --app=<dir> --database=<file> --php=<port>
//     --log=<the PHP server's log> --secrets=<file> --program=<name>:<port>:<port without PHP>..
//     [--left=<name>:<port of the program that leaves to PHP what it can't answer>..]

const OWN_COOKIE = 'lodge-own';
const SESSION_COOKIE = 'lodge-session';
// Another password's hash: the password changed elsewhere.
const OTHER_HASH = '$2y$04$abcdefghijklmnopqrstuuJ7r1m0q3v5x7z9B1D3F5H7J9L1N3P5R';

/** The visitor's browser: its cookies, as they came. */
final class Browser
{
    /** @var array<string, string> */
    public array $cookies = [];

    /** @var (Closure(array<string, string>): string)|null what an answer's XSRF-TOKEN is to its session */
    public static ?Closure $xsrf = null;

    /**
     * @param  array<string, string>|null  $form
     * @param  array{string, string}|null  $raw  the body as it is, after its type
     * @return array{status: int, location: string, kind: string, body: string, cookies: list<string>, xsrf: string}
     */
    public function ask(int $port, string $page, bool $json = false, ?array $form = null, bool $keep = false, string $referer = '', ?array $raw = null): array
    {
        $headers = ['Host: localhost', 'User-Agent: lodge', 'Expect:', 'Accept: '.($json ? 'application/json' : 'text/html')];
        if ($referer !== '') {
            $headers[] = "Referer: $referer";
        }
        if ($this->cookies !== []) {
            $headers[] = 'Cookie: '.implode('; ', array_map(fn ($n, $v) => "$n=$v", array_keys($this->cookies), $this->cookies));
        }
        $curl = curl_init("http://127.0.0.1:$port$page");
        curl_setopt_array($curl, [CURLOPT_RETURNTRANSFER => true, CURLOPT_HEADER => true, CURLOPT_HTTPHEADER => $headers, CURLOPT_TIMEOUT => 30, CURLOPT_PROXY => '']);
        if ($form !== null) {
            curl_setopt($curl, CURLOPT_POSTFIELDS, http_build_query($form));
        }
        if ($raw !== null) {
            curl_setopt_array($curl, [CURLOPT_POSTFIELDS => $raw[1], CURLOPT_HTTPHEADER => ["Content-Type: $raw[0]", ...$headers]]);
        }
        $answer = curl_exec($curl);
        if ($answer === false) {
            fwrite(STDERR, "$port$page: ".curl_error($curl)."\n");
            exit(2);
        }
        $size = curl_getinfo($curl, CURLINFO_HEADER_SIZE);
        $got = ['status' => curl_getinfo($curl, CURLINFO_RESPONSE_CODE), 'location' => '', 'kind' => '', 'body' => substr($answer, $size), 'cookies' => []];
        foreach (explode("\r\n", substr($answer, 0, $size)) as $line) {
            [$name, $value] = explode(': ', $line, 2) + [1 => ''];
            match (strtolower($name)) {
                'location' => $got['location'] = $value,
                'content-type' => $got['kind'] = strtolower($value),
                'set-cookie' => $got['cookies'][] = $value,
                default => null,
            };
        }
        $names = [];
        $values = [];
        foreach ($got['cookies'] as $line) {
            [$name, $value] = explode('=', explode(';', $line)[0], 2);
            if ($name === OWN_COOKIE) {
                continue;
            }
            $gone = preg_match('/max-age=0(;|$)/i', $line) === 1;
            $values[$name] = $value;
            $names[] = $name.($gone ? ' (deleted)' : '');
            if ($keep) {
                $this->cookies[$name] = $value;
            }
        }
        sort($names);
        $got['cookies'] = $names;
        $got['xsrf'] = self::$xsrf === null ? '' : (self::$xsrf)($values);

        return $got;
    }
}

$options = getopt('', ['mode:', 'auth-session:', 'collect:', 'app:', 'database:', 'php:', 'log:', 'secrets:', 'program:', 'left:']);
$mode = $options['mode'];
$authed = $options['auth-session'] === 'yes';
$php = (int) $options['php'];
$programs = [];
foreach ((array) $options['program'] as $program) {
    [$name, $port, $off] = explode(':', $program);
    $programs[$name] = [(int) $port, (int) $off];
}
$db = new PDO('sqlite:'.$options['database'], options: [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION, PDO::ATTR_TIMEOUT => 10]);

// The token in XSRF-TOKEN is the one of the session the same answer names: a script sends it back.
$open = function (string $cookie): string {
    $sealed = json_decode(base64_decode(rawurldecode($cookie)), true);
    $key = base64_decode(substr(getenv('APP_KEY'), strlen('base64:')));
    $plain = openssl_decrypt($sealed['value'], 'aes-256-cbc', $key, 0, base64_decode($sealed['iv']));

    return substr($plain, strpos($plain, '|') + 1);
};
Browser::$xsrf = function (array $cookies) use ($db, $options, $open): string {
    if (! isset($cookies['XSRF-TOKEN'], $cookies[SESSION_COOKIE])) {
        return 'none';
    }
    $id = $open($cookies[SESSION_COOKIE]);
    $file = $options['app'].'/storage/framework/sessions/'.$id;
    $row = $db->prepare('select payload from sessions where id = ?');
    $row->execute([$id]);
    $raw = getenv('SESSION_DRIVER') === 'database' ? base64_decode((string) $row->fetchColumn()) : (is_file($file) ? file_get_contents($file) : '');
    $session = json_decode($raw, true) ?? @unserialize($raw, ['allowed_classes' => false]);
    $token = is_array($session) ? $session['_token'] ?? 'no token' : 'no session';
    $sent = $open($cookies['XSRF-TOKEN']);

    return match (true) {
        $sent === $token => "the session's",
        $token === 'no session' => 'for a session that was not saved',
        $sent === '' => $token === 'no token' ? 'empty, the session has no token' : 'empty',
        default => 'another',
    };
};

$done = 0;
$failures = [];
$check = function (bool $same, string $what) use (&$done, &$failures, $mode): void {
    if ($same) {
        $done++;
    } else {
        $failures[] = $what;
        echo "FAIL $mode: $what\n";
    }
};
$secret = function (string $text) use ($options): void {
    if (strlen($text) >= 20) {
        file_put_contents($options['secrets'], $text."\n".str_replace('/', '\\/', $text)."\n", FILE_APPEND);
    }
};
$store = function (Browser $browser, string $how) use ($options): string {
    $process = proc_open([PHP_BINARY, __DIR__.'/store.php', $options['app'], $browser->cookies[SESSION_COOKIE], $how], [1 => ['pipe', 'w']], $pipes);
    $out = stream_get_contents($pipes[1]);
    if (proc_close($process) !== 0) {
        fwrite(STDERR, "store.php $how failed\n");
        exit(2);
    }

    return $out;
};

$tamper = fn (string $how) => fn (Browser $b) => $secret($store($b, $how));
$set = fn (string $column, ?string $value) => fn (Browser $b, string $email) => $db->prepare("update users set $column = ? where email = ?")->execute([$value, $email]);
$changed = $set('password', OTHER_HASH);
$deleted = fn (Browser $b, string $email) => $db->prepare('delete from users where email = ?')->execute([$email]);
$noSession = function (Browser $b): void {
    unset($b->cookies[SESSION_COOKIE], $b->cookies['XSRF-TOKEN']);
};
$both = fn (Closure $a, Closure $z) => function (Browser $b, string $email) use ($a, $z): void {
    $a($b, $email);
    $z($b, $email);
};
$none = fn () => null;
$guard = file_get_contents($options['app'].'/vendor/laravel/framework/src/Illuminate/Auth/SessionGuard.php');
// A newer Laravel's login keeps the password hash in the session. After an older one's, AuthenticateSession does on
// the next page.
$sealed = str_contains($guard, "'password_hash_'");
// Laravel compares the password hash in the remember cookie itself from 12.69.0 and 13.30.1 on. Before those only
// AuthenticateSession does, and without it the cookie outlives the password.
$guarded = str_contains($guard, '$recaller->hash()');
echo "$mode: Laravel's guard ".($guarded ? 'compares' : "doesn't compare")." the remember cookie's password hash\n";

// Name; logs in, asks to be remembered; what happens then; who PHP takes the visitor for, without and with
// AuthenticateSession; the calls a page takes (session/touch + auth/user), without and with it.
$states = [
    ['logged in', true, false, $none, 'in', 'in', '1+0', '1+0'],
    ['logged in, asked to be remembered', true, true, $none, 'in', 'in', '1+0', '1+0'],
    ['logged in, email not verified', true, false, $set('email_verified_at', null), 'unverified', 'unverified', '1+0', '1+0'],
    ['no cookies', false, false, function (Browser $b): void {
        $b->cookies = [];
    }, 'out', 'out', '1+0', '1+0'],
    ['a session without a login', false, false, $none, 'out', 'out', '1+0', '1+0'],
    ["a session cookie that isn't one", true, false, function (Browser $b): void {
        $b->cookies[SESSION_COOKIE] = 'nothing';
    }, 'out', 'out', '1+0', '1+0'],
    ['expired session', true, false, $tamper('age'), 'out', 'out', '1+0', '1+0'],
    ['expired session, remembered', true, true, $tamper('age'), 'in', 'in', '1+0', '1+0'],
    ['password changed elsewhere', true, false, $changed, 'in', 'ended', '1+0', '2+0'],
    ['password changed elsewhere, remembered', true, true, $changed, 'in', 'ended', '1+0', '2+0'],
    ["the session's older hash form", true, false, $tamper('plain'), 'in', 'in', '1+0', '1+0'],
    ['the older form, password changed', true, false, $both($tamper('plain'), $changed), 'in', 'ended', '1+0', '2+0'],
    ['no hash in the session', true, false, $tamper('none'), 'in', 'in', '1+0', '1+0'],
    ['deleted user', true, false, $deleted, 'out', 'out', '1+1', '1+1'],
    ['deleted user, remembered', true, true, $deleted, 'out', 'out', '1+1', '1+1'],
    ['only the remember cookie', true, true, $noSession, 'in', 'in', '1+0', '1+0'],
    ['only the remember cookie, email not verified', true, true, $both($noSession, $set('email_verified_at', null)), 'unverified', 'unverified', '1+0', '1+0'],
    ['only the remember cookie, password changed', true, true, $both($noSession, $changed), $guarded ? 'out' : 'in', $guarded ? 'out' : 'ended', '1+0', $guarded ? '1+0' : '2+0'],
];
// What PHP answers each visitor: a state that wasn't really made is found out.
$pages = [
    ['/', false, ['in' => 200, 'unverified' => 200, 'out' => 200, 'ended' => 302]],
    ['/login', false, ['in' => 302, 'unverified' => 302, 'out' => 200, 'ended' => 302]],
    ['/desk', false, ['in' => 200, 'unverified' => 200, 'out' => 302, 'ended' => 302]],
    ['/me', true, ['in' => 200, 'unverified' => 200, 'out' => 401, 'ended' => 401]],
    ['/verify', false, ['in' => 200, 'unverified' => 200, 'out' => 302, 'ended' => 302]],
    ['/keys', false, ['in' => 200, 'unverified' => 302, 'out' => 302, 'ended' => 302]],
    ['/keys', true, ['in' => 200, 'unverified' => 403, 'out' => 401, 'ended' => 401]],
];

// A new visitor for every answer, all named the same, with the state made anew.
$count = 0;
$visitor = function (array $state) use (&$count, $db, $mode, $php, $sealed): array {
    $email = sprintf('visitor-%s-%05d@example.com', $mode, ++$count);
    $db->prepare("insert into users (name, email, email_verified_at, password, created_at, updated_at) select name, ?, email_verified_at, password, created_at, updated_at from users where email = 'ada@example.com'")->execute([$email]);
    $id = $db->lastInsertId();
    $browser = new Browser;
    $door = $browser->ask($php, '/login', keep: true);
    if ($state[1]) {
        preg_match('/name="_token" value="([A-Za-z0-9]{40})"/', $door['body'], $token);
        $form = ['_token' => $token[1] ?? '', 'email' => $email, 'password' => 'password'] + ($state[2] ? ['remember' => '1'] : []);
        $entered = $browser->ask($php, '/login', form: $form, keep: true);
        if ($entered['status'] !== 302 || ! str_ends_with($entered['location'], '/desk')) {
            fwrite(STDERR, "no login: {$entered['status']} {$entered['location']}\n");
            exit(2);
        }
        if (! $sealed) {
            $browser->ask($php, '/desk', keep: true);
        }
    }
    $state[3]($browser, $email);

    return [$browser, $email, $id];
};
$forget = fn (string $email) => $db->prepare('delete from users where email = ?')->execute([$email]);
$plain = function (array $answer, string $email, string $id) use ($sealed): array {
    if (! $sealed && $answer['status'] === 419) {
        // The programs have the error page of the Laravel they were generated from.
        $answer['body'] = '';
    }
    $answer['body'] = preg_replace('/(name="_token" value=")[A-Za-z0-9]{40}"/', '$1TOKEN"', $answer['body']);
    $answer['body'] = str_replace([$email, "Member $id:", "\"id\":$id,"], ['EMAIL', 'Member ID:', '"id":ID,'], $answer['body']);

    return $answer;
};
$short = fn (array $a) => "{$a['status']} {$a['location']} {$a['kind']} ".strlen($a['body']).' bytes ['.implode(', ', $a['cookies'])."], XSRF-TOKEN: {$a['xsrf']}";
$calls = function (int $from) use ($options): string {
    usleep(30_000);
    $lines = file_get_contents($options['log'], offset: $from);
    // One line for a request, by PHP's server or by the framework's server.php, whose form differs.
    $of = fn (string $path) => max(substr_count($lines, " POST /_cognate-bridge/$path"), substr_count($lines, " [POST] URI: /_cognate-bridge/$path"));
    $touch = $of('session/touch');
    $user = $of('auth/user');
    $other = $of('') - $touch - $user;

    return "$touch+$user".($other === 0 ? '' : " and $other others");
};
$logged = function () use ($options): int {
    clearstatcache();

    return filesize($options['log']);
};
$deletes = fn (array $cookies) => array_filter($cookies, fn ($c) => str_starts_with($c, 'remember_web_') && str_ends_with($c, '(deleted)')) !== [];

$secret((string) $db->query("select password from users where email = 'ada@example.com'")->fetchColumn());
$secret(OTHER_HASH);
// A garbage collection at every request: Laravel loses the session it makes in an expired row's place, unless a
// login gives it another ID. The programs keep it; what PHP keeps, they must.
if ($options['collect'] === 'yes') {
    $lost = 0;
    foreach (array_filter($states, fn (array $state) => str_starts_with($state[0], 'expired session')) as $state) {
        foreach ($pages as [$page, $json]) {
            $answers = [];
            foreach (['php' => [$php]] + $programs as $program => [$port]) {
                [$browser, $email] = $visitor($state);
                $answers[$program] = $browser->ask($port, $page, $json)['xsrf'];
                $forget($email);
            }
            $lost += $answers['php'] === "the session's" ? 0 : 1;
            foreach ($programs as $program => $_) {
                $check($answers[$program] === "the session's", "$state[0], $page, $program: XSRF-TOKEN: $answers[$program], PHP $answers[php]");
            }
        }
    }
    $check($lost > 0, 'PHP lost no session, so nothing was measured');
    echo "$mode: PHP lost $lost sessions; $done checks passed, ".count($failures)." failed\n";
    exit($failures === [] ? 0 : 1);
}
foreach ($states as $state) {
    [$name, , $remembered] = $state;
    $who = $state[$authed ? 5 : 4];
    foreach ($pages as [$page, $json, $statuses]) {
        $what = "$name, $page".($json ? ' as JSON' : '');
        [$browser, $email, $id] = $visitor($state);
        $want = $plain($browser->ask($php, $page, $json), $email, $id);
        // Where the browser goes next: a session that isn't really ended would send it round in circles.
        $next = $want['status'] === 302 ? $plain($browser->ask($php, '/login'), $email, $id) : null;
        $forget($email);
        if ($want['status'] !== $statuses[$who]) {
            $check(false, "$what: PHP answers {$short($want)}, and the state is made for {$statuses[$who]}");

            continue;
        }
        $check($want['xsrf'] === ($who === 'ended' ? 'empty, the session has no token' : "the session's"), "$what: PHP's XSRF-TOKEN is {$want['xsrf']}");
        if ($who === 'ended' && $remembered) {
            $check($deletes($want['cookies']), "$what: PHP deletes the remember cookie");
        }
        foreach ($programs as $program => [$port]) {
            [$browser, $email, $id] = $visitor($state);
            $from = $logged();
            $got = $plain($browser->ask($port, $page, $json), $email, $id);
            $made = $calls($from);
            $check($got === $want, "$what, $program: {$short($got)}, PHP {$short($want)}");
            // A page kept for after the login takes a save more, where the touch couldn't tell a guest.
            $sent = $want['status'] === 302 && ! in_array($page, ['/', '/login'], true);
            // So does a page that may ask who is logged in, where the remember cookie tells: once it asked.
            $late = $page === '/' && ! $authed && $remembered && $who !== 'out' && (str_contains($name, 'expired') || str_contains($name, 'only the'));
            $saves = $late || $sent && ($who === 'unverified' || ($who === 'out' && str_ends_with($state[$authed ? 7 : 6], '+1')));
            $check($made === $state[$authed ? 7 : 6].($saves ? ' and 1 others' : ''), "$what, $program: $made calls");
            if ($next !== null) {
                $then = $plain($browser->ask($port, '/login'), $email, $id);
                $check([$then['status'], $then['location'], $then['body']] === [$next['status'], $next['location'], $next['body']], "$what, $program, then /login: {$short($then)}, PHP {$short($next)}");
            }
            if ($name === 'logged in') {
                $again = $plain($browser->ask($php, $page, $json), $email, $id);
                $check($again['body'] === $want['body'], "$what: PHP after $program: {$short($again)}");
            }
            $forget($email);
        }
    }
    echo "$mode: $name: asked\n";
}

// The database session's row, whose user, address and browser "log out other devices" goes by.
$owner = function (?array $row, string $id): ?array {
    if ($row !== null && $row['user_id'] !== null) {
        $row['user_id'] = (string) $row['user_id'] === $id ? 'the visitor' : 'another';
    }

    return $row;
};
// What an answer leaves in PHP's session: what PHP's own leaves.
foreach ($states as $state) {
    [$name, $login] = $state;
    $ended = $authed && $state[5] === 'ended';
    $bare = $name === 'no hash in the session';
    if (($name !== 'logged in' && ! $bare && ! $ended) || str_starts_with($name, 'only the')) {
        continue;
    }
    foreach (['/', '/desk'] as $page) {
        $want = null;
        foreach (['php' => [$php]] + $programs as $program => [$port]) {
            [$browser, $email, $id] = $visitor($state);
            $tamper('mark')($browser);
            $before = json_decode($store($browser, 'dump'), true);
            $browser->ask($port, $page);
            $after = json_decode($store($browser, 'dump'), true);
            $forget($email);
            $has = fn (array $s, string $key) => array_filter($s['keys'], fn ($k) => str_starts_with($k, $key)) !== [];
            $made = $has($before, 'cart') && $has($before, 'login_web_') && $has($before, 'password_hash_web') === (($sealed || $authed) && ! $bare);
            $kept = $has($after, 'cart') && $has($after, 'login_web_') && $after['token'] === $before['token'] && $has($after, 'password_hash_web') === ($authed || ($sealed && ! $bare));
            $left = $has($after, 'cart') || $has($after, 'login_web_') || $has($after, 'password_hash_web') || $after['token'] === $before['token'];
            $check($made && ($ended ? ! $left : $kept), "$name, $page: the session after $program has ".implode(' ', $after['keys']));
            // The pages the visitor came from and wanted too, which PHP keeps in a session it ends.
            $keys = [$after['keys'], $after['previous'], $after['intended'], $after['flash']];
            $row = $owner($after['row'], $id);
            if ($program === 'php') {
                $want = [$keys, $row];
            } else {
                $check([$keys, $row] === $want, "$name, $page: the session after $program: ".json_encode([$keys, $row]).', PHP '.json_encode($want));
            }
        }
    }
}

// What a form leaves for the next page: PHP's session has it once, whoever answers the form and whoever
// shows the page.
$board = 'http://localhost/board';
$forms = [
    ['pinned', '/board', ['title' => 'Bread & "salt"'], $board, 302, 'Pinned: Bread &amp; &quot;salt&quot;'],
    ['not valid', '/board', ['title' => 'A title that is much too long'], $board, 302, 'value="A title that is much too long"'],
    ['empty', '/board', ['title' => ''], $board, 302, 'The title field is required.'],
    ['without a Referer', '/board', ['title' => ''], '', 302, 'The title field is required.'],
    ['refused by the handler', '/board/full', ['title' => 'Wood'], $board, 302, 'The board is full.'],
    ['sent from another page', '/board', ['title' => ''], 'http://localhost/desk', 302, 'The title field is required.'],
    ['sent from another site', '/board', ['title' => ''], 'https://elsewhere.example/page?b=2&a=1', 302, 'The title field is required.'],
    ['into its own error bag', '/board', ['title' => '', '_error_bag' => 'note'], $board, 302, null],
    ['with input the app never flashes', '/board', ['title' => '', 'pin' => '1234', 'password' => 'secret', 'card' => ['name' => 'Ada', 'cvc' => '999']], $board, 302, 'The title field is required.'],
    ['without a token', '/board', ['title' => 'Wood', '_token' => 'wrong'], $board, 419, null],
];
$state = $states[0];
foreach ($forms as [$form, $to, $fields, $referer, $status, $shown]) {
    $want = null;
    foreach (['php' => [$php]] + $programs as $program => [$port]) {
        $what = "$state[0], a form $form, $program";
        [$browser, $email, $id] = $visitor($state);
        preg_match('/name="_token" value="([A-Za-z0-9]{40})"/', $browser->ask($php, '/board', keep: true)['body'], $token);
        $from = $logged();
        $sent = $plain($browser->ask($port, $to, form: $fields + ['_token' => $token[1] ?? ''], keep: true, referer: $referer), $email, $id);
        $made = $calls($from);
        $left = json_decode($store($browser, 'dump'), true);
        unset($left['token']);
        $left['row'] = $owner($left['row'], $id);
        $check(($left['input'] ?? null) === null || array_intersect(['pin', 'password'], array_keys($left['input'])) === [], "$what: the session keeps ".json_encode($left['input']));
        // PHP shows the page after a program's form; the program shows it after PHP's, below.
        $seen = [];
        foreach ([$php, $port] as $asked) {
            $seen[] = $plain($browser->ask($asked, '/board'), $email, $id)['body'];
        }
        $forget($email);
        if ($program === 'php') {
            $want = [$sent, $left, $seen];
            $check($sent['status'] === $status && ($shown === null || (str_contains($seen[0], $shown) && ! str_contains($seen[1], $shown))), "$what: {$short($sent)} then $seen[0]");

            continue;
        }
        $check($sent === $want[0], "$what: {$short($sent)}, PHP {$short($want[0])}");
        $check($left === $want[1], "$what: the session has ".json_encode($left).', PHP '.json_encode($want[1]));
        $check($seen === $want[2], "$what: then ".json_encode($seen).', PHP '.json_encode($want[2]));
        // One touch that saves nothing, one save.
        $check($made === '1+0 and 1 others', "$what: $made calls");
    }
    foreach ($programs as $program => [$port]) {
        [$browser, $email, $id] = $visitor($state);
        preg_match('/name="_token" value="([A-Za-z0-9]{40})"/', $browser->ask($php, '/board', keep: true)['body'], $token);
        $browser->ask($php, $to, form: $fields + ['_token' => $token[1] ?? ''], keep: true, referer: $referer);
        $seen = array_map(fn () => $plain($browser->ask($port, '/board'), $email, $id)['body'], [1, 2]);
        $forget($email);
        $check($seen === $want[2], "$state[0], a form $form answered by PHP, then $program: ".json_encode($seen));
    }
}
echo "$mode: forms: asked\n";
// Where a redirect goes that PHP's session decides, and the page a guest comes back to after the login: what
// PHP's session names, whoever wrote it and whoever reads it.
$elsewhere = 'https://elsewhere.example/page?b=2&a=1';
[$member, $unverified, $stranger, $guest, $doubtful] = [$states[0], $states[2], $states[3], $states[4], $states[13]];
// Name; the visitor; the pages PHP answers first; the page asked; as JSON; the form; the Referer; where PHP
// sends the browser; the page it keeps for after the login; the calls.
$flows = [
    ['back()', $member, ['/board'], '/back', false, null, '', '/board', null, '1+0'],
    ['back() to the Referer', $member, ['/board'], '/back', false, null, 'http://localhost/desk?x=1', '/desk?x=1', null, '1+0'],
    ['back() to another site', $member, ['/board'], '/back', false, null, $elsewhere, $elsewhere, null, '1+0'],
    ['back() from nowhere', $stranger, [], '/back', false, null, '', 'http://localhost', null, '1+0'],
    ['a form that goes back', $member, ['/board'], '/board/turn', false, [], '', '/board', null, '1+0 and 1 others'],
    ['a guest', $guest, [], '/keys?b=2&a=1', false, null, '', '/login', 'http://localhost/keys?a=1&b=2', '1+0'],
    ['a guest from another page', $guest, ['/'], '/desk', false, null, 'http://localhost/', '/login', 'http://localhost/desk', '1+0'],
    ['a new guest', $stranger, [], '/desk', false, null, '', '/login', 'http://localhost/desk', '1+0'],
    ['a guest that wants JSON', $guest, [], '/me', true, null, '', '', null, '1+0'],
    ["a guest's form", $guest, ['/login'], '/board', false, ['title' => 'Wood'], '', '/login', 'http://localhost/login', '1+0 and 1 others'],
    ["a guest's form from another page", $guest, ['/login'], '/board', false, ['title' => 'Wood'], 'http://localhost/', '/login', 'http://localhost/', '1+0 and 1 others'],
    ["a guest's form that wants JSON", $guest, ['/login'], '/board', true, ['title' => 'Wood'], '', '', null, '1+0 and 1 others'],
    ['a member whose user is gone', $doubtful, [], '/desk', false, null, '', '/login', 'http://localhost/desk', '1+1 and 1 others'],
    ['a member with an unverified email', $unverified, [], '/keys', false, null, '', '/verify', 'http://localhost/keys', '1+0 and 1 others'],
];
foreach ($flows as [$flow, $state, $first, $page, $json, $form, $referer, $to, $kept, $takes]) {
    $want = null;
    foreach (['php' => [$php]] + $programs as $program => [$port]) {
        // Who the browser asks next, for the page it was kept from: once, then the page the code names.
        foreach (array_unique([$port, $php]) as $next) {
            $what = "$flow, $program, then ".($next === $php ? 'php' : $program);
            [$browser, $email, $id] = $visitor($state);
            $token = [];
            foreach ($first as $before) {
                preg_match('/name="_token" value="([A-Za-z0-9]{40})"/', $browser->ask($php, $before, keep: true)['body'], $token);
            }
            $from = $logged();
            $sent = $plain($browser->ask($port, $page, $json, $form === null ? null : $form + ['_token' => $token[1] ?? ''], true, $referer), $email, $id);
            $made = $calls($from);
            $left = json_decode($store($browser, 'dump'), true);
            unset($left['token']);
            $left['row'] = $owner($left['row'], $id);
            $then = [];
            foreach (['/resume', '/resume', '/back'] as $asked) {
                $answer = $browser->ask($next, $asked, keep: true);
                $then[] = [$answer['status'], $answer['location']];
            }
            $forget($email);
            if ($want === null) {
                $want = [$sent, $left, $then];
                $check($to === '' ? $sent['location'] === '' && $sent['status'] === 401 : $sent['status'] === 302 && str_ends_with($sent['location'], $to), "$what: {$short($sent)}");
                $check($left['intended'] === $kept, "$what: the session keeps ".json_encode($left['intended']));
                $check(array_column($then, 1) === [$kept ?? 'http://localhost/desk', 'http://localhost/desk', $then[2][1]], "$what: then ".json_encode($then));

                continue;
            }
            $check($sent === $want[0], "$what: {$short($sent)}, PHP {$short($want[0])}");
            $check($left === $want[1], "$what: the session has ".json_encode($left).', PHP '.json_encode($want[1]));
            $check($then === $want[2], "$what: ".json_encode($then).', PHP '.json_encode($want[2]));
            $check($made === $takes, "$what: $made calls");
        }
    }
}
// The whole way: a program sends a guest to the login, PHP logs the visitor in and sends it on.
foreach ($programs as $program => [$port]) {
    [$browser, $email] = $visitor($guest);
    $browser->ask($port, '/keys', keep: true);
    preg_match('/name="_token" value="([A-Za-z0-9]{40})"/', $browser->ask($port, '/login', keep: true)['body'], $token);
    $in = $browser->ask($php, '/login', form: ['_token' => $token[1] ?? '', 'email' => $email, 'password' => 'password'], keep: true);
    $check($in['status'] === 302 && $in['location'] === 'http://localhost/keys', "a guest $program sent to the login, then in: {$short($in)}");
    $check($browser->ask($port, '/keys')['status'] === 200, "a guest $program sent to the login, then in, then /keys");
    $forget($email);
}
echo "$mode: redirects: asked\n";
// A remember cookie logs its user in when a request first asks who is logged in: with another ID and token,
// for good. A page that never asks logs nobody in, whatever the database's row then says.
$asleep = $both(fn (Browser $b) => $b->ask($php, '/board', keep: true), $tamper('out'));
$visitors = [$states[7], $states[15], ['a session without its login, remembered', true, true, $asleep]];
// Page; as JSON; whether it asks, without and with AuthenticateSession; the calls, without and with it.
$visits = [
    ['/', false, true, true, '1+0 and 1 others', '1+0'],
    ['/login', false, true, true, '1+0', '1+0'],
    ['/desk', false, true, true, '1+0', '1+0'],
    ['/me', true, true, true, '1+0', '1+0'],
    ['/back', false, false, true, '1+0 and 1 others', '1+0'],
    ['/resume', false, false, true, '1+0 and 1 others', '1+0 and 1 others'],
];
$named = fn (Browser $b) => isset($b->cookies[SESSION_COOKIE]) ? $store($b, 'id') : null;
foreach ($visitors as $state) {
    foreach ($visits as [$page, $json, $public, $checked, $few, $many]) {
        $want = null;
        foreach (['php' => [$php]] + $programs as $program => [$port]) {
            $what = "$state[0], $page, $program";
            [$browser, $email, $id] = $visitor($state);
            $before = $named($browser);
            $from = $logged();
            $first = $browser->ask($port, $page, $json, keep: true);
            $made = $calls($from);
            $after = $named($browser);
            $left = json_decode($store($browser, 'dump'), true);
            unset($left['token']);
            $left['row'] = $owner($left['row'], $id);
            // What it prints is good for a form, and the next page needs no more.
            preg_match('/name="_token" value="([A-Za-z0-9]{40})"/', $first['body'], $token);
            $from = $logged();
            $form = $page !== '/' ? null : $browser->ask($port, '/board', form: ['title' => 'Oak', '_token' => $token[1] ?? ''], keep: true)['status'];
            $formed = $calls($from);
            $from = $logged();
            $again = $plain($browser->ask($port, '/me', true, keep: true), $email, $id);
            $later = $calls($from);
            $moved = $named($browser) !== $after;
            $forget($email);
            $got = [$plain($first, $email, $id), $left, $before === $after, $form, $again, $moved];
            if ($want === null) {
                $want = $got;
                $asks = $authed ? $checked : $public;
                $in = array_filter($left['keys'], fn ($k) => str_starts_with($k, 'login_web_')) !== [];
                $check($in === $asks && $moved === ! $asks && ($before === $after) === (! $asks && $before !== null) && $form === ($page === '/' ? 302 : null) && $again['status'] === 200, "$what: ".json_encode($got));

                continue;
            }
            $check($got === $want, "$what: ".json_encode($got).', PHP '.json_encode($want));
            $check($made === ($authed ? $many : $few), "$what: $made calls");
            $check($later === '1+0' && ($form === null || $formed === '1+0 and 1 others'), "$what, then: $formed and $later calls");
        }
    }
    if ($state !== $visitors[2]) {
        continue;
    }
    // A form is checked with the token the browser has, and leaves what it flashes in the new session.
    foreach (['Wood', 'A title that is much too long'] as $title) {
        $want = null;
        foreach (['php' => [$php]] + $programs as $program => [$port]) {
            $what = "$state[0], a form ($title), $program";
            [$browser, $email, $id] = $visitor($states[1]);
            preg_match('/name="_token" value="([A-Za-z0-9]{40})"/', $browser->ask($php, '/board', keep: true)['body'], $token);
            $tamper('out')($browser);
            $before = $named($browser);
            $from = $logged();
            $sent = $plain($browser->ask($port, '/board', form: ['title' => $title, '_token' => $token[1] ?? ''], keep: true, referer: $board), $email, $id);
            $made = $calls($from);
            $left = json_decode($store($browser, 'dump'), true);
            unset($left['token']);
            $left['row'] = $owner($left['row'], $id);
            $got = [$sent, $left, $before === $named($browser), $plain($browser->ask($port, '/board'), $email, $id)['body']];
            $forget($email);
            if ($want === null) {
                $want = $got;
                $check($sent['status'] === 302 && ! $got[2] && str_contains($got[3], $title), "$what: ".json_encode($got));

                continue;
            }
            $check($got === $want, "$what: ".json_encode($got).', PHP '.json_encode($want));
            $check($made === '1+0 and 1 others', "$what: $made calls");
        }
    }
}
// A remember cookie that is no good logs nobody in, and another member's logs in that member.
$recaller = fn (Browser $b) => array_values(array_filter(array_keys($b->cookies), fn ($n) => str_starts_with($n, 'remember_web_')))[0];
$rewrite = function (Browser $b, string $as) use ($options, $recaller, $secret): void {
    $name = $recaller($b);
    $process = proc_open([PHP_BINARY, __DIR__.'/store.php', $options['app'], $b->cookies[$name], "recaller:$name:$as"], [1 => ['pipe', 'w']], $pipes);
    $b->cookies[$name] = stream_get_contents($pipes[1]);
    if (proc_close($process) !== 0 || $b->cookies[$name] === '') {
        fwrite(STDERR, "store.php recaller failed\n");
        exit(2);
    }
};
$ada = (string) $db->query("select id from users where email = 'ada@example.com'")->fetchColumn();
$bad = [
    ["that isn't one", fn (Browser $b) => $b->cookies[$recaller($b)] = 'nothing'],
    ['that nobody encrypted', fn (Browser $b) => $rewrite($b, 'plain')],
    ['that names another member', fn (Browser $b) => $rewrite($b, $ada)],
    ['from before a logout elsewhere', $set('remember_token', str_repeat('n', 60))],
    ['of a deleted member', $deleted],
    ['from before a password change', $changed],
    ['of another member', null],
];
foreach ($bad as [$name, $spoil]) {
    // Whose cookie still logs in, and whose AuthenticateSession ends the session.
    $old = ! $guarded && $spoil === $changed;
    $in = $spoil === null || ($old && ! $authed);
    $ends = $old && $authed;
    foreach ([['/', false], ['/desk', false], ['/me', true], ['/back', false]] as [$page, $json]) {
        $want = null;
        foreach (['php' => [$php]] + $programs as $program => [$port]) {
            $what = "a remember cookie $name, $page, $program";
            [$browser, $email, $id] = $visitor($states[1]);
            $tamper('out')($browser);
            [$mail, $member] = [$email, $id];
            if ($spoil === null) {
                [$other, $mail, $member] = $visitor($states[1]);
                $browser->cookies[$recaller($browser)] = $other->cookies[$recaller($other)];
            } else {
                $spoil($browser, $email);
            }
            $before = $named($browser);
            $from = $logged();
            $first = $plain($browser->ask($port, $page, $json, keep: true), $mail, $member);
            $made = $calls($from);
            $left = json_decode($store($browser, 'dump'), true);
            unset($left['token']);
            $left['row'] = $owner($left['row'], $member);
            $got = [$first, $left, $before === $named($browser), $plain($browser->ask($port, '/me', true), $mail, $member)];
            $forget($email);
            $forget($mail);
            if ($want === null) {
                $want = $got;
                $check($got[3]['status'] === ($in ? 200 : 401) && ($in || $got[2] === ! $ends) && $deletes($first['cookies']) === $ends, "$what: ".json_encode($got));

                continue;
            }
            $check($got === $want, "$what: ".json_encode($got).', PHP '.json_encode($want));
            $late = $in && ! $authed && in_array($page, ['/', '/back'], true);
            $check($made === ($ends ? '2+0' : ($late ? '1+0 and 1 others' : '1+0')), "$what: $made calls");
        }
    }
}
// A file of the disk Laravel serves, through a signed URL, and with arrays where the URL has text.
$file = 'storage/app/private/signed.txt';
$bases = [$options['app']];
foreach ($programs as $program => [$port]) {
    $bases[] = dirname($options['app'])."/run-$program-$port";
}
foreach ($bases as $base) {
    if (! is_dir(dirname("$base/$file"))) {
        mkdir(dirname("$base/$file"), recursive: true);
    }
    file_put_contents("$base/$file", 'signed');
}
$signed = fn (string $query): string => "/storage/signed.txt?$query".($query === '' ? '' : '&').'signature='.hash_hmac('sha256', rtrim("/storage/signed.txt?$query", '?'), getenv('APP_KEY'));
$until = 'expires='.(time() + 3600);
// Laravel before 13.7 reads an array in another way, and the programs are generated from a later one.
$urls = file_get_contents($options['app'].'/vendor/laravel/framework/src/Illuminate/Routing/UrlGenerator.php');
$strict = str_contains($urls, '! is_string($signature)') && str_contains($urls, '! is_string($expires)');
foreach ([
    'signed' => [$signed($until), 200],
    'signed, for ever' => [$signed(''), 200],
    'expired' => [$signed('expires=1'), 404],
    'without a signature' => ["/storage/signed.txt?$until", 404],
    'a list as the upload' => [$signed("$until&upload[]=1"), 200],
    'an upload' => [$signed("$until&upload=1"), 404],
    ...$strict ? [
        'a list as the signature' => ["/storage/signed.txt?$until&signature[]=x", 404],
        'an array as the signature' => ["/storage/signed.txt?$until&signature[a]=1", 404],
        'the signature, then a list' => [$signed($until).'&signature[]=x', 404],
        'a list as the expiry, signed' => [$signed('expires[]=9999999999'), 404],
        'an array as the expiry, signed' => [$signed('expires[a]=9999999999'), 404],
    ] : [],
] as $case => [$page, $status]) {
    $want = null;
    foreach (['php' => [$php]] + $programs as $program => [$port]) {
        $answer = (new Browser)->ask($port, $page);
        $got = [$answer['status'], $status === 200 ? $answer['body'] : ''];
        $want ??= $got;
        $check($got === $want && $got[0] === $status, "a served file, $case, $program: ".json_encode($got).', PHP '.json_encode($want));
    }
}
// A session that lost its login and keeps the hash of an earlier one: AuthenticateSession ends it.
foreach ([['/', false], ['/desk', false], ['/me', true], ['/back', false], ['/resume', false]] as [$page, $json]) {
    $want = null;
    foreach (['php' => [$php]] + $programs as $program => [$port]) {
        $what = "remembered, with another login's password hash, $page, $program";
        [$browser, $email, $id] = $visitor($states[1]);
        $tamper('stale')($browser);
        $before = $named($browser);
        $from = $logged();
        $first = $plain($browser->ask($port, $page, $json, keep: true), $email, $id);
        $made = $calls($from);
        $left = json_decode($store($browser, 'dump'), true);
        unset($left['token']);
        $left['row'] = $owner($left['row'], $id);
        $got = [$first, $left, $before === $named($browser)];
        $forget($email);
        if ($want === null) {
            $want = $got;
            $check(! $authed || ($first['status'] === ($json ? 401 : 302) && $deletes($first['cookies'])), "$what: ".json_encode($got));

            continue;
        }
        $check($got === $want, "$what: ".json_encode($got).', PHP '.json_encode($want));
        if ($authed) {
            $check($made === '2+0', "$what: $made calls");
        }
    }
}
// A visitor who sees only the programs' pages after the login: a password changed elsewhere ends the session all the
// same, though an older Laravel's login leaves no password hash in it. Every page is one call.
foreach ($authed ? ['php' => [$php]] + $programs : [] as $program => [$port]) {
    foreach ([$states[0], $states[1]] as $state) {
        $what = "$state[0], then only the pages of $program";
        [$browser, $email] = $visitor($state);
        $tamper('none')($browser);
        foreach (['/desk', '/', '/me'] as $page) {
            $from = $logged();
            $seen = $browser->ask($port, $page, $page === '/me', keep: true)['status'];
            $made = $calls($from);
            $check($seen === 200 && ($program === 'php' || $made === '1+0'), "$what, $page: $seen, $made calls");
        }
        $changed($browser, $email);
        $ended = $browser->ask($port, '/desk', keep: true);
        $check($ended['status'] === 302 && str_ends_with($ended['location'], '/login'), "$what, the password changed elsewhere: {$short($ended)}");
        $check($browser->ask($port, '/me', true)['status'] === 401, "$what, the password changed elsewhere, then /me");
        $forget($email);
    }
}
// Another request ends the session while this one runs. PHP goes by the copy it read, on a public page too.
foreach ($authed ? [$states[8], $states[9]] : [] as $state) {
    foreach ([['/', false], ['/desk', false], ['/me', true], ['/back', false]] as [$page, $json]) {
        $want = null;
        foreach (['php' => [$php]] + $programs as $program => [$port]) {
            $what = "$state[0], ended by another request meanwhile, $page, $program";
            [$browser, $email, $id] = $visitor($state);
            $between = $options['app'].'/storage/app/between';
            if ($want !== null) {
                file_put_contents($between, json_encode([PHP_BINARY, __DIR__.'/store.php', $options['app'], $browser->cookies[SESSION_COOKIE], 'empty']));
            }
            $from = $logged();
            $first = $plain($browser->ask($port, $page, $json, keep: true), $email, $id);
            $made = $calls($from);
            clearstatcache();
            $ran = ! is_file($between);
            $left = json_decode($store($browser, 'dump'), true);
            $forget($email);
            // PHP's copy has no token until the next request, a program's session has one at once.
            unset($first['xsrf']);
            $in = array_filter($left['keys'], fn ($k) => str_starts_with($k, 'login_web_')) !== [];
            $got = [$first, $in, $left['intended']];
            if ($want === null) {
                $want = $got;
                $check($first['status'] === ($json ? 401 : 302) && ! $in, "$what: ".json_encode($got));

                continue;
            }
            $check($ran, "$what: nothing ran between the touches");
            $check($got === $want, "$what: ".json_encode($got).', PHP '.json_encode($want));
            $check($made === '2+0', "$what: $made calls");
        }
    }
}
// A page that can't be shown, after the touch logged the visitor in: the error names the new session, which has
// the visitor's data.
foreach ($programs as $program => [$port]) {
    $what = "remembered, on a page that answers 500, $program";
    [$browser, $email] = $visitor($states[1]);
    foreach (['mark', 'unread', 'out'] as $how) {
        $tamper($how)($browser);
    }
    $before = $named($browser);
    $failed = $browser->ask($port, '/board', keep: true);
    $check($failed['status'] === 500 && $failed['cookies'] === ['XSRF-TOKEN', SESSION_COOKIE] && $failed['xsrf'] === "the session's", "$what: {$short($failed)}");
    if ($named($browser) === $before) {
        // The login gave the session another ID and deleted this one: there may be nothing left to read.
        $check(false, "$what: the browser still has the cookie of the session from before the login");
        $forget($email);

        continue;
    }
    $left = json_decode($store($browser, 'dump'), true);
    $in = array_filter($left['keys'], fn ($k) => str_starts_with($k, 'login_web_')) !== [];
    $check($in && in_array('cart', $left['keys'], true), "$what: the session has ".implode(' ', $left['keys']));
    $check($browser->ask($port, '/me', true)['status'] === 200, "$what, then /me");
    $forget($email);
}
// A session an attacker planted: the login leaves it, whoever answers.
foreach (['php' => [$php]] + $programs as $program => [$port]) {
    foreach (['/', '/desk'] as $page) {
        [$attacker, $email] = $visitor($states[4]);
        [$victim, $mine] = $visitor($states[1]);
        $victim->cookies[SESSION_COOKIE] = $attacker->cookies[SESSION_COOKIE];
        $victim->ask($port, $page, keep: true);
        $check($victim->ask($port, '/me', true)['status'] === 200 && $named($victim) !== $named($attacker), "a planted session, $page, $program: the victim is in, elsewhere");
        $check($attacker->ask($port, '/me', true)['status'] === 401 && $attacker->ask($php, '/me', true)['status'] === 401, "a planted session, $page, $program: the attacker stays out");
        $forget($email);
        $forget($mine);
    }
}
echo "$mode: remembered: asked\n";

// Without PHP nobody is taken for a guest.
foreach ($programs as $program => [, $off]) {
    foreach ([$states[0], $states[3]] as $state) {
        foreach ($pages as [$page, $json]) {
            [$browser, $email] = $visitor($state);
            $got = $browser->ask($off, $page, $json);
            $check($got['status'] === 502 && $got['location'] === '', "without PHP, {$state[0]}, $page, $program: {$short($got)}");
            $forget($email);
        }
    }
}

// What a program can't answer is PHP's in the one generated to leave it there, and 501 in the other.
foreach ((array) ($options['left'] ?? []) as $program) {
    [$name, $port] = explode(':', $program);
    $asked = ['php' => $php, 'left' => (int) $port, 'stub' => $programs[$name][0]];
    foreach ([
        'a login' => [$states[4], '/login', ['password' => 'password'], 200],
        'a login, remembered' => [$states[4], '/login', ['password' => 'password', 'remember' => '1'], 200],
        'a wrong password' => [$states[4], '/login', ['password' => 'wrong'], 401],
        'no password' => [$states[4], '/login', [], 401],
        'another token' => [$states[4], '/login', ['password' => 'password', '_token' => 'another'], 401],
        'a login of a member who is in' => [$states[0], '/login', ['password' => 'password'], 200],
        'a logout' => [$states[0], '/logout', [], 401],
        'a logout of a guest' => [$states[4], '/logout', [], 401],
    ] as $case => [$state, $page, $form, $after]) {
        $got = [];
        foreach ($asked as $who => $at) {
            [$browser, $email, $id] = $visitor($state);
            $form += ['_token' => ''];
            $token = $form['_token'] ?: $open($browser->cookies['XSRF-TOKEN']);
            $got[$who] = $plain($browser->ask($at, $page, form: ['_token' => $token, 'email' => $email] + $form, keep: true), $email, $id);
            if ($who !== 'stub') {
                $me = $browser->ask($at, '/me', true)['status'];
                $check($me === $after, "$case, $name, $who: then /me answers $me");
            }
            $forget($email);
        }
        $check($got['left'] === $got['php'], "$case, $name: {$short($got['left'])}, PHP {$short($got['php'])}");
        if (in_array($case, ['a login', 'a logout'], true)) {
            $check($got['stub']['status'] === 501, "$case, $name without its routes left to PHP: {$short($got['stub'])}");
        }
    }
    // A page of the app's own whose view stops at what only PHP prints: PHP answers it, once.
    $got = [];
    foreach (['php' => $php, 'left' => (int) $port] as $who => $at) {
        [$browser, $email, $id] = $visitor($states[0]);
        $db->prepare('update users set name = ? where email = ?')->execute(['界界界', $email]);
        $from = $logged();
        $got[$who] = $plain($browser->ask($at, '/desk', keep: true), $email, $id);
        // $calls waits for the last line of PHP's log.
        $calls($from);
        $whole = substr_count(file_get_contents($options['log'], offset: $from), '/_cognate-bridge/forward/desk');
        $check($whole === ($who === 'left' ? 1 : 0), "a page that stops in its view, $name, $who: PHP answered $whole forwarded requests");
        $me = $browser->ask($at, '/me', true)['status'];
        $check($me === 200, "a page that stops in its view, $name, $who: then /me answers $me");
        $forget($email);
    }
    $check($got['left'] === $got['php'] && str_contains($got['php']['body'], '界界界'), "a page that stops in its view, $name: {$short($got['left'])}, PHP {$short($got['php'])}");
    // The session has expired, and its ID stays the browser's: there is no page before this one, for PHP neither.
    $got = [];
    foreach (['php' => $php, 'left' => (int) $port] as $who => $at) {
        [$browser, $email, $id] = $visitor($states[7]);
        $db->prepare('update users set name = ? where email = ?')->execute(['界界界', $email]);
        $got[$who] = $plain($browser->ask($at, '/desk', keep: true), $email, $id);
        $forget($email);
    }
    $check($got['left'] === $got['php'] && str_contains($got['php']['body'], 'From http://localhost</p>'), "an expired session, on a page that stops, $name: {$short($got['left'])}, PHP {$short($got['php'])}");
    // That page holds the session only for what PHP would miss: a flash, and without a Referer the page before
    // it. Otherwise it is one call, as any other page.
    $wide = fn (string $email) => $db->prepare('update users set name = ? where email = ?')->execute(['界界界', $email]);
    foreach ([
        'nothing flashed' => [false, 'http://localhost/', '1+0'],
        'nothing flashed, no Referer' => [false, '', '1+0 and 1 others'],
        'a flash' => [true, 'http://localhost/', '1+0 and 1 others'],
        'a flash, no Referer' => [true, '', '1+0 and 1 others'],
    ] as $case => [$flashed, $referer, $held]) {
        foreach ([false, true] as $stops) {
            $what = "a page that may stop, $case, ".($stops ? 'and does' : "and doesn't").", $name";
            $got = [];
            foreach (['php' => $php, 'left' => (int) $port] as $who => $at) {
                [$browser, $email, $id] = $visitor($states[0]);
                // The page before this one, whatever the login asked for.
                $browser->ask($php, '/keys', keep: true);
                $before = json_decode($store($browser, 'dump'), true)['previous']['url'] ?? null;
                $check($before === 'http://localhost/keys', "$what: the page before is ".json_encode($before));
                if ($flashed) {
                    $tamper('flash')($browser);
                }
                if ($stops) {
                    $wide($email);
                }
                $from = $logged();
                $first = $plain($browser->ask($at, '/desk', keep: true, referer: $referer), $email, $id);
                $made = $calls($from);
                if ($who === 'left') {
                    // One that stops saves nothing after the touch: PHP answers it.
                    $check($made === ($stops ? '1+0' : $held), "$what: $made calls");
                }
                $dumped = json_decode($store($browser, 'dump'), true);
                unset($dumped['token'], $dumped['row']);
                $from = $logged();
                $again = $plain($browser->ask($at, '/desk', keep: true), $email, $id);
                $made = $calls($from);
                if ($who === 'left' && ! $stops) {
                    $check($made === '1+0', "$what, then once more: $made calls");
                }
                $got[$who] = [$first, $dumped, $again];
                $forget($email);
            }
            $check($got['left'] === $got['php'], "$what: ".json_encode($got['left']).', PHP '.json_encode($got['php']));
            $shown = ($flashed ? 'Seen once.' : 'nothing flashed').' From '.($referer === '' ? 'http://localhost/keys' : $referer).'</p>';
            $check(str_contains($got['php'][0]['body'], $shown) === $stops && ! str_contains($got['php'][2]['body'], 'Seen once.'), "$what: PHP shows {$got['php'][0]['body']}");
        }
    }
    // The app's own form: what its code reads as PHP does it answers. PHP answers the rest of the requests,
    // which it gets once and whole, before the program asked for the session.
    $box = function (array $fields): array {
        $parts = array_map(fn ($name, $value) => "--Box\r\nContent-Disposition: form-data; name=\"$name\"\r\n\r\n$value\r\n", array_keys($fields), $fields);

        return ['multipart/form-data; boundary=Box', implode('', $parts)."--Box--\r\n"];
    };
    foreach ([
        'a title' => [['title' => 'Bread'], false, 'Pinned: Bread'],
        'no title' => [['title' => ''], false, 'The title field is required.'],
        'a title in a multipart form' => [['title' => 'Bread'], true, 'Pinned: Bread'],
        'no title in a multipart form' => [['title' => ''], true, 'The title field is required.'],
    ] as $case => [$fields, $multipart, $shown]) {
        $got = [];
        foreach (['php' => $php, 'left' => (int) $port] as $who => $at) {
            [$browser, $email, $id] = $visitor($states[0]);
            $fields['_token'] = $open($browser->cookies['XSRF-TOKEN']);
            $from = $logged();
            $sent = $multipart
                ? $browser->ask($at, '/board', keep: true, referer: 'http://localhost/board', raw: $box($fields))
                : $browser->ask($at, '/board', form: $fields, keep: true, referer: 'http://localhost/board');
            $made = $calls($from);
            $lines = file_get_contents($options['log'], offset: $from);
            $whole = substr_count($lines, '/_cognate-bridge/forward/board');
            if ($who === 'left') {
                $check($multipart ? $whole === 1 && $made === '0+0 and 1 others' : $whole === 0 && str_starts_with($made, '1+0'), "$case, $name: PHP answered $whole requests, $made calls");
            }
            $first = $browser->ask((int) $port, '/board', keep: true);
            $again = $browser->ask((int) $port, '/board', keep: true);
            $check(str_contains($first['body'], $shown) && ! str_contains($again['body'], $shown), "$case, $name, $who: the board shows it ".substr_count($first['body'], $shown).' and '.substr_count($again['body'], $shown).' times');
            $got[$who] = [$plain($sent, $email, $id), $plain($first, $email, $id)];
            $forget($email);
        }
        $check($got['left'] === $got['php'], "$case, $name: {$short($got['left'][0])}, PHP {$short($got['php'][0])}");
    }
    [$browser, $email] = $visitor($states[0]);
    foreach (['{', '{"title": "Bread"', "{\"title\": \"\xFF\"}"] as $body) {
        $from = $logged();
        $refused = $browser->ask((int) $port, '/board', true, raw: ['application/json', $body]);
        usleep(30_000);
        $lines = file_get_contents($options['log'], offset: $from);
        $check($refused['status'] === 400 && $lines === '', "a body that isn't JSON, $name: {$short($refused)}, PHP's log: $lines");
    }
    $forget($email);
    // The page at the same path stays the program's.
    [$browser, $email] = $visitor($states[4]);
    $from = $logged();
    $page = $browser->ask((int) $port, '/login');
    $made = $calls($from);
    $check($page['status'] === 200 && $made === '1+0', "the page of the login, $name: {$short($page)}, $made calls");
    $forget($email);
}

echo "$mode: $done checks passed, ".count($failures)." failed\n";
exit($failures === [] ? 0 : 1);
