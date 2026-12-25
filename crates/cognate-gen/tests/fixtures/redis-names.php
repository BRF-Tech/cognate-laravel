<?php

declare(strict_types=1);

/*
 * Writes redis-names.json: where Laravel puts a job of the `redis` queue (the keys of two prefixes and two
 * queues, what an environment variable makes of the prefix, and which settings of config/database.php
 * decide it), the queue it takes for one without a name, and what blank settings do. Run it from a Laravel app's directory (one
 * with vendor/ and Laravel's own config/database.php), with the redis extension, APP_KEY, and
 * REDIS_PORT naming an empty server:
 *
 *   php crates/cognate-gen/tests/fixtures/redis-names.php
 *
 * Laravel 12 and 13 throw other errors for a blank setting, so each writes its own (error_12, error_13) and
 * redis-names.json has both. The rest is the same in the two.
 */

use Illuminate\Queue\DatabaseQueue;
use Illuminate\Queue\RedisQueue;
use Illuminate\Redis\RedisManager;
use Illuminate\Support\Facades\DB;

$root = getcwd();
require $root.'/vendor/autoload.php';
$app = require $root.'/bootstrap/app.php';
if ($argc > 1) {
    $app->useEnvironmentPath($argv[1]);
}
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

if ($argc > 1) {
    // What a variable is in the process, and what the configuration makes of it.
    echo json_encode(['getenv' => getenv($argv[2]), 'server' => $_SERVER[$argv[2]] ?? null, 'value' => config($argv[3])], JSON_THROW_ON_ERROR);
    exit;
}

$raw = new Redis;
$raw->connect(getenv('REDIS_HOST') ?: '127.0.0.1', (int) getenv('REDIS_PORT'));

/** The database and the key a job lands in. */
$landed = function (array $redis, ?string $queue, ?string $connection = 'default') use ($app, $raw): string {
    $raw->flushAll();
    $on = new RedisQueue(new RedisManager($app, 'phpredis', $redis), 'default', $connection);
    $on->setContainer($app);
    $on->pushRaw('{"id":"1"}', $queue);
    $found = [];
    foreach (range(0, 3) as $database) {
        $raw->select($database);
        foreach ($raw->keys('*') as $key) {
            if (! str_ends_with($key, ':notify')) {
                $found[] = $database.' '.$key;
            }
        }
    }
    if (count($found) !== 1) {
        throw new RuntimeException('keys: '.implode(', ', $found));
    }

    return $found[0];
};
$server = "'host' => env('REDIS_HOST', '127.0.0.1'), 'port' => env('REDIS_PORT', '6379')";

$keys = [];
foreach ([['shop/a_', 'default'], ['shop_a_', 'default'], ['a_', 'b_mail'], ['a_b_', 'mail'], ['mağaza_', 'default'], ['magaza_', 'default'], ['ma?aza_', 'default'], ['', 'default']] as [$prefix, $queue]) {
    $redis = ['options' => ['prefix' => $prefix], 'default' => eval("return [$server, 'database' => '0'];")];
    $keys[] = ['prefix' => $prefix, 'queue' => $queue, 'key' => $landed($redis, $queue)];
}

/** What a variable set in the process, or in the .env file, is there. */
$read = function (string $name, ?string $set, string $from, string $setting) use ($root): array {
    $dir = sys_get_temp_dir().'/redis-names-'.getmypid();
    is_dir($dir) || mkdir($dir);
    file_put_contents("$dir/.env", $from === '.env' ? "$name=$set\n" : '');
    // proc_open() leaves out a variable whose text is blank, env(1) doesn't.
    $run = proc_open([
        'env', '-u', $name, 'APP_NAME=My Shop', ...$set !== null && $from === 'process' ? ["$name=$set"] : [],
        PHP_BINARY, __FILE__, $dir, $name, $setting,
    ], [['file', '/dev/null', 'r'], ['pipe', 'w'], STDERR], $pipes, $root);
    $text = stream_get_contents($pipes[1]);
    if (proc_close($run) !== 0) {
        exit(1);
    }
    unlink("$dir/.env");
    rmdir($dir);
    $got = json_decode($text, true, flags: JSON_THROW_ON_ERROR);
    if ($got['getenv'] !== ($set ?? false) || $got['server'] !== $set) {
        throw new RuntimeException("$name from $from: $text");
    }

    return ['set' => $set, 'from' => $from, 'value' => $got['value']];
};
$prefix = 'database.redis.options.prefix';
$environment = [$read('REDIS_PREFIX', null, 'process', $prefix)];
foreach (['', 'null', 'own_'] as $set) {
    foreach (['process', '.env'] as $from) {
        $environment[] = $read('REDIS_PREFIX', $set, $from, $prefix);
    }
}
// Laravel 12 and 13 write the default differently: only whose it is counts.
$environment[0]['value'] = str_contains($environment[0]['value'], 'my') ? 'of the app' : throw new RuntimeException('no app name');

// The other variables of the queue's connection.
$blank = [];
foreach ([
    'REDIS_URL' => 'database.redis.default.url',
    'REDIS_HOST' => 'database.redis.default.host',
    'REDIS_PORT' => 'database.redis.default.port',
    'REDIS_USERNAME' => 'database.redis.default.username',
    'REDIS_PASSWORD' => 'database.redis.default.password',
    'REDIS_DB' => 'database.redis.default.database',
    'REDIS_QUEUE_CONNECTION' => 'queue.connections.redis.connection',
    'REDIS_QUEUE' => 'queue.connections.redis.queue',
] as $name => $setting) {
    foreach (['', 'null'] as $set) {
        foreach (['process', '.env'] as $from) {
            $blank[] = ['name' => $name] + $read($name, $set, $from, $setting);
        }
    }
}

// Where a job goes with one setting blank or null; key: null where PHP throws.
$settings = [];
$error = 'error_'.explode('.', $app->version())[0];
foreach (['url', 'scheme', 'host', 'port', 'username', 'password', 'database'] as $name) {
    foreach (['', null] as $value) {
        $redis = array_replace(eval("return [$server, 'database' => '0'];"), [$name => $value]);
        try {
            $settings[] = ['name' => $name, 'value' => $value, 'key' => $landed(['default' => $redis], 'default'), $error => null];
        } catch (Throwable $e) {
            $settings[] = ['name' => $name, 'value' => $value, 'key' => null, $error => $e::class];
        }
    }
}
$connections = [];
foreach (['', null] as $connection) {
    $connections[] = ['connection' => $connection, 'key' => $landed(['default' => eval("return [$server, 'database' => '0'];")], 'default', $connection)];
}

// plain: what the connection's own settings and the shared prefix say.
$sections = [];
foreach ([
    ['0 shared_queues:default', "'options' => ['prefix' => 'shared_'], 'default' => [$server, 'database' => '0']"],
    ['0 shared_queues:default', "'options' => ['prefix' => 'shared_'], 'default' => [$server, 'database' => '0', 'prefix' => null]"],
    ['2 queues:default', "'default' => [$server, 'database' => '2']"],
    ['2 queues:default', "'options' => ['prefix' => null], 'default' => [$server, 'database' => '2', 'name' => 'jobs']"],
    ['0 shared_queues:default', "'options' => ['prefix' => 'shared_'], 'default' => [$server, 'database' => '0', 'prefix' => 'own_']"],
    ['0 shared_queues:default', "'options' => ['prefix' => 'shared_'], 'default' => [$server, 'database' => '0', 'options' => ['prefix' => 'own_']]"],
    ['0 shared_queues:default', "'options' => ['prefix' => 'shared_', 'database' => '3'], 'default' => [$server, 'database' => '0']"],
    ['2 shared_queues:default', "'options' => ['prefix' => 'shared_', 'database' => null], 'default' => [$server, 'database' => '2']"],
] as [$plain, $php]) {
    $sections[] = ['php' => $php, 'plain' => $plain, 'key' => $landed(eval("return [$php];"), 'default')];
}

$queues = [];
$redis = ['default' => eval("return [$server, 'database' => '0'];")];
config(['database.connections.names' => ['driver' => 'sqlite', 'database' => ':memory:', 'prefix' => '']]);
$database = DB::connection('names');
$database->statement('CREATE TABLE jobs (id INTEGER PRIMARY KEY, queue TEXT, payload TEXT, attempts INTEGER, reserved_at INTEGER, available_at INTEGER, created_at INTEGER)');
foreach ([null, '', '0', '00', 'mail'] as $queue) {
    $queues[] = ['driver' => 'redis', 'queue' => $queue, 'on' => str_replace('0 queues:', '', $landed($redis, $queue))];
    $database->table('jobs')->delete();
    $on = new DatabaseQueue($database, 'jobs', 'default');
    $on->setContainer($app);
    $on->pushRaw('{}', $queue);
    $queues[] = ['driver' => 'database', 'queue' => $queue, 'on' => $database->table('jobs')->value('queue')];
}
$raw->flushAll();

echo json_encode(compact('keys', 'environment', 'blank', 'settings', 'connections', 'sections', 'queues'), JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n";
