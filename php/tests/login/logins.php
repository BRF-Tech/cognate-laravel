<?php

declare(strict_types=1);

// php logins.php seed <database>: a member for each kind of stored password hash.
// php logins.php ask <PHP's log> <the Rust program's> <the Go program's>: each logs in at all three.

const PORTS = ['PHP' => 8510, 'Rust' => 8520, 'Go' => 8530];

/** @return array<string, string> the stored hash by what it is */
function hashes(): array
{
    $good = password_hash('password', PASSWORD_BCRYPT, ['cost' => 4]);

    return [
        'bcrypt' => $good,
        'older-prefix' => '$2a$'.substr($good, 4),
        'other-prefix' => '$2b$'.substr($good, 4),
        'cost-too-low' => '$2y$03'.substr($good, 6),
        'cost-too-high' => '$2y$32'.substr($good, 6),
        'cost-no-number' => '$2y$0x'.substr($good, 6),
        'cut-short' => substr($good, 0, 59),
        'too-long' => $good.'a',
        'md5' => md5('password'),
        'argon' => '$argon2id$v=19$m=65536,t=4,p=1$c29tZXNhbHRzb21lc2FsdA$RdescudvJCsgt3ub+b7dWRWJTmaaJObG',
        'plain' => 'password',
        'empty' => '',
    ];
}

/** @return array{int, string, string} the status, the headers and the body */
function ask(int $port, string $method, string $path, array $cookies, ?array $form = null): array
{
    $jar = implode('; ', array_map(fn ($name, $value) => "$name=$value", array_keys($cookies), $cookies));
    $context = stream_context_create(['http' => [
        'method' => $method,
        'header' => "Cookie: $jar\r\nContent-Type: application/x-www-form-urlencoded\r\nConnection: close\r\n",
        'content' => $form === null ? '' : http_build_query($form),
        'follow_location' => 0,
        'ignore_errors' => true,
        'timeout' => 30,
    ]]);
    $body = file_get_contents("http://127.0.0.1:$port$path", false, $context);
    if ($body === false) {
        throw new RuntimeException("no answer from port $port");
    }
    $headers = implode("\n", http_get_last_response_headers());
    preg_match('/^HTTP\/\S+ (\d+)/', $headers, $status);

    return [(int) $status[1], $headers, $body];
}

/** @return array<string, string> */
function cookies(string $headers): array
{
    preg_match_all('/^set-cookie: ([^=]+)=([^;\n]*)/im', $headers, $set, PREG_SET_ORDER);

    return array_column($set, 2, 1);
}

/** What a login gives a visitor: the status, where it sends them, and who they are there. */
function login(int $port, string $email, string $password): string
{
    [, $headers, $page] = ask($port, 'GET', '/login', []);
    $cookies = cookies($headers);
    preg_match('/name="_token" value="([^"]+)"/', $page, $token);
    [$status, $headers] = ask($port, 'POST', '/login', $cookies, ['_token' => $token[1] ?? '', 'email' => $email, 'password' => $password]);
    preg_match('/^location: (.*)$/im', $headers, $to);
    [$desk] = ask($port, 'GET', '/desk', array_merge($cookies, cookies($headers)));

    return $status.' '.(parse_url(trim($to[1] ?? ''), PHP_URL_PATH) ?? '')." desk $desk";
}

if ($argv[1] === 'seed') {
    $database = new PDO('sqlite:'.$argv[2]);
    $database->setAttribute(PDO::ATTR_ERRMODE, PDO::ERRMODE_EXCEPTION);
    $add = $database->prepare("insert into users (name, email, password, created_at, updated_at) values (?, ?, ?, '2026-01-02 03:04:05', '2026-01-02 03:04:05')");
    foreach (hashes() as $name => $hash) {
        $add->execute([$name, "$name@example.com", $hash]);
    }
    exit(0);
}

$logs = array_combine(array_keys(PORTS), array_slice($argv, 2));
$failed = 0;
$raised = 0;
foreach ([...array_keys(hashes()), 'nobody'] as $name) {
    foreach (['password', 'another'] as $password) {
        $got = [];
        $said = [];
        foreach (PORTS as $front => $port) {
            $from = is_file($logs[$front]) ? filesize($logs[$front]) : 0;
            $got[$front] = login($port, "$name@example.com", $password);
            clearstatcache();
            $said[$front] = is_file($logs[$front]) ? (string) file_get_contents($logs[$front], offset: $from) : '';
        }
        $what = "$name, ".($password === 'password' ? 'the right password' : 'a wrong password');
        // PHP's own words, which each program has to log too.
        $message = null;
        if (str_starts_with($got['PHP'], '500')) {
            $raised++;
            if (! preg_match('/production\.ERROR: (.+?) \{"/', $said['PHP'], $error)) {
                echo "$what: PHP answers 500 and logs no exception\n";
                $failed++;

                continue;
            }
            $message = $error[1];
        }
        foreach (['Rust', 'Go'] as $front) {
            if ($got[$front] !== $got['PHP']) {
                echo "$what: PHP {$got['PHP']}, $front {$got[$front]}\n";
                $failed++;
            } elseif ($message !== null && ! str_contains($said[$front], $message)) {
                echo "$what: PHP says \"$message\", $front logs ".json_encode(substr($said[$front], 0, 400))."\n";
                $failed++;
            }
        }
        echo "$what: {$got['PHP']}".($message === null ? '' : " ($message)")."\n";
    }
}
if ($raised === 0) {
    echo "PHP raised no exception: the hashes don't test what they should\n";
    $failed++;
}
echo $failed === 0 ? "every login is PHP's\n" : "$failed differ\n";
exit($failed === 0 ? 0 : 1);
