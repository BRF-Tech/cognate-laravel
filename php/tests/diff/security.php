<?php

declare(strict_types=1);

/*
 * The replay shim's guarantees, end to end, against a real Laravel copy.
 *
 *   php php/tests/diff/security.php <work-dir>
 *
 * <work-dir> is a `cognate-diff record` work directory of php/tests/fixtures/diff-app (its
 * app/ copy has vendor/ and brf-tech/cognate-laravel installed). The script starts PHP's built-in
 * server on that copy several times and sends `POST /api/notes`, a route behind `auth`,
 * with `X-Cognate-Replay-Act-As: web:1`:
 *
 *   - without COGNATE_DIFF_REPLAY=1           -> the header is ignored: 401
 *   - with APP_ENV=production                -> the header is ignored: 401
 *   - with the copy's marker moved away      -> the header is ignored: 401 (not a copy)
 *   - wrong or missing token                 -> 403 X-Cognate-Replay-Diff-Error
 *   - a forwarding header from loopback      -> 403
 *   - from a non-loopback address            -> 403 (skipped when the host has none)
 *   - loopback, right token                  -> 201 (the shim works)
 *
 * Every server is stopped before the script exits.
 */

if ($argc !== 2 || ! is_file($argv[1].'/app/.cognate-diff-replay')) {
    fwrite(STDERR, "usage: php php/tests/diff/security.php <cognate-diff work dir with app/.cognate-diff-replay>\n");
    exit(2);
}

$work = rtrim(str_replace('\\', '/', (string) realpath($argv[1])), '/');
$app = $work.'/app';
$marker = $app.'/.cognate-diff-replay';
$token = (string) (json_decode((string) file_get_contents($marker), true)['token'] ?? '');
$dir = $work.'/security';
$failures = 0;
$servers = [];

$check = static function (bool $ok, string $what) use (&$failures): void {
    fwrite(STDOUT, ($ok ? 'ok   ' : 'FAIL ').$what."\n");
    if (! $ok) {
        $failures++;
    }
};

foreach (['storage/app/private', 'storage/framework/cache/data', 'storage/framework/sessions', 'storage/framework/views', 'storage/logs', 'cache'] as $sub) {
    if (! is_dir($dir.'/'.$sub)) {
        mkdir($dir.'/'.$sub, 0777, true);
    }
}
$db = $dir.'/database.sqlite';
file_put_contents($db, '');

$baseEnv = [
    'PATH' => (string) getenv('PATH'),
    'HOME' => (string) getenv('HOME'),
    'APP_ENV' => 'testing',
    'DB_CONNECTION' => 'sqlite',
    'DB_DATABASE' => $db,
    'DB_URL' => '',
    'CACHE_STORE' => 'array',
    'SESSION_DRIVER' => 'array',
    'QUEUE_CONNECTION' => 'sync',
    'LARAVEL_STORAGE_PATH' => $dir.'/storage',
    'APP_SERVICES_CACHE' => $dir.'/cache/services.php',
    'APP_PACKAGES_CACHE' => $dir.'/cache/packages.php',
    'APP_CONFIG_CACHE' => $dir.'/cache/config.php',
    'APP_ROUTES_CACHE' => $dir.'/cache/routes.php',
    'APP_EVENTS_CACHE' => $dir.'/cache/events.php',
];

// The database: the app's migrations, then one user.
$migrate = proc_open([PHP_BINARY, 'artisan', 'migrate', '--force', '--no-interaction'], [1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes, $app, $baseEnv);
$out = stream_get_contents($pipes[1]).stream_get_contents($pipes[2]);
$exit = proc_close($migrate);
if ($exit !== 0) {
    fwrite(STDERR, "migrate failed:\n".$out."\n");
    exit(1);
}
$pdo = new PDO('sqlite:'.$db);
$pdo->exec("INSERT INTO users (id, name, email, password, created_at, updated_at) VALUES (1, 'Ada', 'ada@example.test', 'not-a-hash', '2026-01-01 00:00:00', '2026-01-01 00:00:00')");
$pdo = null;

$stopAll = static function () use (&$servers): void {
    foreach ($servers as $key => $proc) {
        if (is_resource($proc)) {
            proc_terminate($proc);
            proc_close($proc);
        }
        unset($servers[$key]);
    }
};
$restoreMarker = static function () use ($marker): void {
    if (! is_file($marker) && is_file($marker.'.moved-by-security-test')) {
        rename($marker.'.moved-by-security-test', $marker);
    }
};
register_shutdown_function($stopAll);
register_shutdown_function($restoreMarker);

$start = static function (array $env, string $host = '127.0.0.1') use ($app, $baseEnv, &$servers): array {
    $probe = stream_socket_server('tcp://'.$host.':0');
    $port = (int) substr(strrchr((string) stream_socket_get_name($probe, false), ':'), 1);
    fclose($probe);
    $router = $app.'/vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php';
    $null = PHP_OS_FAMILY === 'Windows' ? 'NUL' : '/dev/null';
    $proc = proc_open([PHP_BINARY, '-S', $host.':'.$port, $router], [0 => ['file', $null, 'r'], 1 => ['file', $null, 'w'], 2 => ['file', $null, 'w']], $pipes, $app.'/public', array_merge($baseEnv, $env));
    $servers[] = $proc;
    for ($i = 0; $i < 200; $i++) {
        $socket = @stream_socket_client('tcp://'.$host.':'.$port, $errno, $errstr, 0.2);
        if ($socket !== false) {
            fclose($socket);

            return [$host, $port];
        }
        usleep(50_000);
    }
    throw new RuntimeException('server on '.$host.':'.$port.' did not start');
};

$post = static function (array $server, array $headers) {
    [$host, $port] = $server;
    $body = json_encode(['title' => 'Security check']);
    $lines = ['POST /api/notes HTTP/1.1', 'Host: localhost', 'Accept: application/json', 'Content-Type: application/json', 'Content-Length: '.strlen($body), 'Connection: close'];
    foreach ($headers as $name => $value) {
        $lines[] = $name.': '.$value;
    }
    $socket = stream_socket_client('tcp://'.$host.':'.$port, $errno, $errstr, 10);
    fwrite($socket, implode("\r\n", $lines)."\r\n\r\n".$body);
    $response = stream_get_contents($socket);
    fclose($socket);
    preg_match('#^HTTP/\S+ (\d{3})#', (string) $response, $m);
    $head = strstr((string) $response, "\r\n\r\n", true);

    return ['status' => (int) ($m[1] ?? 0), 'refused' => stripos((string) $head, "\nx-cognate-replay-diff-error:") !== false];
};

$actAs = ['X-Cognate-Replay-Act-As' => 'web:1', 'X-Cognate-Replay-Token' => $token];
$stop = static function () use ($stopAll): void {
    $stopAll();
};

// 1. No COGNATE_DIFF_REPLAY: the shim is not registered.
$r = $post($start([]), $actAs);
$check($r['status'] === 401 && ! $r['refused'], 'without COGNATE_DIFF_REPLAY=1 the act-as header is ignored (got '.$r['status'].')');
$stop();
$r = $post($start(['COGNATE_DIFF_REPLAY' => 'true']), $actAs);
$check($r['status'] === 401 && ! $r['refused'], 'COGNATE_DIFF_REPLAY=true is not 1: ignored (got '.$r['status'].')');
$stop();

// 2. Production.
$r = $post($start(['COGNATE_DIFF_REPLAY' => '1', 'APP_ENV' => 'production']), $actAs);
$check($r['status'] === 401 && ! $r['refused'], 'in production the act-as header is ignored (got '.$r['status'].')');
$stop();

// 3. A replay copy.
$replay = $start(['COGNATE_DIFF_REPLAY' => '1']);
$r = $post($replay, $actAs);
$check($r['status'] === 201, 'loopback + right token: the shim authenticates the request (got '.$r['status'].')');
$r = $post($replay, ['X-Cognate-Replay-Act-As' => 'web:1', 'X-Cognate-Replay-Token' => str_repeat('0', 64)]);
$check($r['status'] === 403 && $r['refused'], 'a wrong token is refused (got '.$r['status'].')');
$r = $post($replay, ['X-Cognate-Replay-Act-As' => 'web:1']);
$check($r['status'] === 403 && $r['refused'], 'a missing token is refused (got '.$r['status'].')');
$r = $post($replay, $actAs + ['X-Forwarded-For' => '203.0.113.9']);
$check($r['status'] === 403 && $r['refused'], 'a forwarding header from loopback is refused (got '.$r['status'].')');
$r = $post($replay, $actAs + ['Forwarded' => 'for=203.0.113.9']);
$check($r['status'] === 403 && $r['refused'], 'a Forwarded header is refused (got '.$r['status'].')');
$r = $post($replay, ['X-Cognate-Replay-Act-As' => 'web:999', 'X-Cognate-Replay-Token' => $token]);
$check($r['status'] === 403 && $r['refused'], 'an unknown user is refused, not silently a guest (got '.$r['status'].')');
$r = $post($replay, []);
$check($r['status'] === 401 && ! $r['refused'], 'a request without replay headers is an ordinary request (got '.$r['status'].')');
$stop();

// 4. A non-loopback peer: bind to this host's own non-loopback address.
$ip = null;
foreach (array_filter(explode(' ', trim((string) @shell_exec('hostname -I 2>/dev/null')))) as $candidate) {
    if (filter_var($candidate, FILTER_VALIDATE_IP, FILTER_FLAG_IPV4) !== false && ! str_starts_with($candidate, '127.')) {
        $ip = $candidate;
        break;
    }
}
if ($ip === null) {
    $resolved = gethostbyname((string) gethostname());
    $ip = filter_var($resolved, FILTER_VALIDATE_IP, FILTER_FLAG_IPV4) !== false && ! str_starts_with($resolved, '127.') ? $resolved : null;
}
if ($ip !== null) {
    $r = $post($start(['COGNATE_DIFF_REPLAY' => '1'], $ip), $actAs);
    $check($r['status'] === 403 && $r['refused'], 'a request from a non-loopback address is refused (got '.$r['status'].')');
    $stop();
} else {
    fwrite(STDOUT, "skip a non-loopback request: this host has no non-loopback IPv4 address\n");
}

// 5. Not a replay copy: the marker is moved away (and put back below).
rename($marker, $marker.'.moved-by-security-test');
$r = $post($start(['COGNATE_DIFF_REPLAY' => '1']), $actAs);
$check($r['status'] === 401 && ! $r['refused'], 'without the copy\'s marker the act-as header is ignored (got '.$r['status'].')');
$stop();
$restoreMarker();
$check(is_file($marker), 'the marker is back in place');

fwrite(STDOUT, $failures === 0 ? "\nall ActAs security checks passed\n" : "\n{$failures} ActAs security checks failed\n");
exit($failures === 0 ? 0 : 1);
