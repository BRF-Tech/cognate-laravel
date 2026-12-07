<?php

declare(strict_types=1);

/*
 * cognate-diff PHP unit tests: the parts that need no Laravel.
 *
 *  - ReplayGuard: every way the replay shim refuses to run (no env, production, no or a
 *    foreign marker, a symlinked marker, an app outside the work directory) and every way
 *    it refuses a request (non-loopback peer, forwarding headers, missing or wrong token);
 *  - Workspace: the replay markers are never copied out of a source tree;
 *  - RequestBody: form and multipart encoding;
 *  - DiffCommand: argument parsing;
 *  - X-Cognate-Replay-Config: the secret-key rule, the header's parsing, and the config changes the
 *    recorder captures (RecordRequests::configChanges);
 *  - the exception a recorded response carries (RecordRequests::describeThrowable);
 *  - SmokePath: the path of a smoke request to a route with parameters;
 *  - SmokeInput: the input of a smoke request built from the validator's rules;
 *  - SmokeSource: where an action looks a plain route parameter up.
 *
 * The end-to-end check against a real Laravel copy is php/tests/diff/security.php.
 */

use Cognate\Audit\Facts\Workspace;
use Cognate\Diff\DiffCommand;
use Cognate\Diff\RecordRequests;
use Cognate\Diff\ReplayGuard;
use Cognate\Diff\RequestBody;
use Cognate\Diff\SmokeInput;
use Cognate\Diff\SmokePath;
use Cognate\Diff\SmokeSource;

spl_autoload_register(static function (string $class): void {
    if (str_starts_with($class, 'Cognate\\')) {
        $file = __DIR__.'/../../src/'.str_replace('\\', '/', substr($class, strlen('Cognate\\'))).'.php';
        if (is_file($file)) {
            require $file;
        }
    }
});

$failures = 0;
$check = static function (bool $ok, string $what) use (&$failures): void {
    fwrite(STDOUT, ($ok ? 'ok   ' : 'FAIL ').$what."\n");
    if (! $ok) {
        $failures++;
    }
};

$tmp = rtrim(str_replace('\\', '/', sys_get_temp_dir()), '/').'/cognate-diff-unit-'.getmypid().'-'.bin2hex(random_bytes(3));
mkdir($tmp, 0777, true);
$tmp = str_replace('\\', '/', (string) realpath($tmp));

// A work directory with an app copy inside it.
$work = $tmp.'/work';
$app = $work.'/app';
mkdir($app, 0777, true);
file_put_contents($work.'/'.ReplayGuard::WORKDIR_MARKER, "cognate-diff-workdir\n");
$token = ReplayGuard::writeMarker($app, $work);

// The replay and bridge headers: only they make a request a replay request, never the
// connector's own; the lists are the shared vectors'.
$vectors = json_decode((string) file_get_contents(__DIR__.'/../fixtures/connector-vectors.json'), true);
$lower = static fn (array $names): array => array_map('strtolower', $names);
$check(ReplayGuard::REPLAY_HEADERS === $lower($vectors['headers']['replay']), 'headers: REPLAY_HEADERS is the shared vectors\' replay list');
$check(ReplayGuard::BRIDGE_HEADERS === $lower($vectors['headers']['bridge']), 'headers: BRIDGE_HEADERS is the shared vectors\' bridge list');
foreach (array_merge($vectors['headers']['replay'], $vectors['headers']['bridge']) as $name) {
    $check(ReplayGuard::isReplayHeader($name), "headers: {$name} makes a replay request");
}
foreach ($vectors['headers']['connector'] as $name) {
    $check(! ReplayGuard::isReplayHeader($name), "headers: the connector's {$name} doesn't");
}

// Process checks.
$check(preg_match('/^[0-9a-f]{64}$/', $token) === 1, 'marker: a 64-hex token is written');
$check(ReplayGuard::processProblem($app, '1', 'testing') === null, 'process: a marked copy with COGNATE_DIFF_REPLAY=1 is a replay copy');
foreach ([null, false, '', '0', 'true', 'yes', ' 1', 1] as $value) {
    $check(ReplayGuard::processProblem($app, $value, 'testing') !== null, 'process: refused when COGNATE_DIFF_REPLAY is '.var_export($value, true));
}
foreach (['production', 'PRODUCTION', '', null] as $appEnv) {
    $check(ReplayGuard::processProblem($app, '1', $appEnv) !== null, 'process: refused in app environment '.var_export($appEnv, true));
}

$plain = $tmp.'/plain-app';
mkdir($plain);
$check(ReplayGuard::processProblem($plain, '1', 'local') !== null, 'process: refused for a directory without a marker (an ordinary checkout)');

// A marker copied by hand into another directory names the wrong app.
$moved = $work.'/moved';
mkdir($moved);
copy($app.'/'.ReplayGuard::MARKER, $moved.'/'.ReplayGuard::MARKER);
$check(ReplayGuard::processProblem($moved, '1', 'local') !== null, 'process: refused for a marker written for another directory');

// A marker that is a symlink.
if (function_exists('symlink')) {
    $linked = $work.'/linked';
    mkdir($linked);
    @symlink($app.'/'.ReplayGuard::MARKER, $linked.'/'.ReplayGuard::MARKER);
    if (is_link($linked.'/'.ReplayGuard::MARKER)) {
        $check(ReplayGuard::processProblem($linked, '1', 'local') !== null, 'process: refused for a symlinked marker');
    }
}

// A valid-looking marker whose workspace is not a cognate-diff work directory.
$outside = $tmp.'/outside/app';
mkdir($outside, 0777, true);
file_put_contents($outside.'/'.ReplayGuard::MARKER, json_encode(['token' => str_repeat('a', 64), 'app' => $outside, 'workspace' => $tmp.'/outside']));
$check(ReplayGuard::processProblem($outside, '1', 'local') !== null, 'process: refused when the marker\'s workspace has no work-directory marker');
// ... and one whose app is outside the workspace it names.
file_put_contents($outside.'/'.ReplayGuard::MARKER, json_encode(['token' => str_repeat('a', 64), 'app' => $outside, 'workspace' => $work]));
$check(ReplayGuard::processProblem($outside, '1', 'local') !== null, 'process: refused when the app is outside the marker\'s work directory');
file_put_contents($outside.'/'.ReplayGuard::MARKER, json_encode(['token' => 'short', 'app' => $outside, 'workspace' => $work]));
$check(is_string(ReplayGuard::readMarker($outside)), 'process: refused for a malformed token');

$threw = false;
try {
    ReplayGuard::writeMarker($plain, $tmp);
} catch (RuntimeException) {
    $threw = true;
}
$check($threw, 'marker: not written outside a cognate-diff work directory');

// Request checks.
$ok = ['x-cognate-replay-token' => $token];
$check(ReplayGuard::requestProblem(['REMOTE_ADDR' => '127.0.0.1'], $ok, $token) === null, 'request: loopback IPv4 with the token is allowed');
$check(ReplayGuard::requestProblem(['REMOTE_ADDR' => '::1'], $ok, $token) === null, 'request: loopback IPv6 with the token is allowed');
$check(ReplayGuard::requestProblem(['REMOTE_ADDR' => '::ffff:127.0.0.1'], $ok, $token) === null, 'request: IPv4-mapped loopback is allowed');
foreach (['10.0.0.5', '192.168.1.20', '172.17.0.1', '::ffff:10.0.0.1', 'fe80::1', '0.0.0.0', '', 'localhost', '128.0.0.1'] as $peer) {
    $check(ReplayGuard::requestProblem(['REMOTE_ADDR' => $peer], $ok, $token) !== null, 'request: refused from peer '.var_export($peer, true));
}
$check(ReplayGuard::requestProblem([], $ok, $token) !== null, 'request: refused without REMOTE_ADDR');
foreach (ReplayGuard::FORWARDING_HEADERS as $header) {
    $check(ReplayGuard::requestProblem(['REMOTE_ADDR' => '127.0.0.1'], $ok + [$header => ['1.2.3.4']], $token) !== null, 'request: refused with forwarding header '.$header);
}
$check(ReplayGuard::requestProblem(['REMOTE_ADDR' => '127.0.0.1'], [], $token) !== null, 'request: refused without a token');
$check(ReplayGuard::requestProblem(['REMOTE_ADDR' => '127.0.0.1'], ['x-cognate-replay-token' => str_repeat('0', 64)], $token) !== null, 'request: refused with a wrong token');
$check(ReplayGuard::requestProblem(['REMOTE_ADDR' => '127.0.0.1'], ['x-cognate-replay-token' => [$token, $token]], $token) !== null, 'request: refused with a repeated token header');
$check(ReplayGuard::requestProblem(['REMOTE_ADDR' => '127.0.0.1'], ['x-cognate-replay-token' => [$token]], $token) === null, 'request: a token given as a one-element header list is allowed');

// The recorded answers of a replayed request's HTTP client calls (X-Cognate-Replay-Http-Fakes).
$answers = [
    ['method' => 'POST', 'url' => 'https://hooks.test/in', 'status' => 202, 'body' => ['text' => 'queued']],
    ['method' => 'GET', 'url' => 'https://down.test/', 'connection_failed' => 'cURL error 6'],
];
$encoded = base64_encode((string) json_encode($answers));
$check(ReplayGuard::decodeHttpFakes($encoded) === $answers, 'http fakes: base64 of a JSON list decodes');
foreach (['', 'e30=', base64_encode('[1]'), base64_encode('[{"url":"x"}]'), 'not base64!'] as $bad) {
    $check(ReplayGuard::decodeHttpFakes($bad) === null, 'http fakes: refused '.var_export($bad, true));
}
// The shape is bounded: plain values only, nothing PHP would build an object from.
$shapes = [
    'an unknown key (a class to build)' => [['method' => 'GET', 'url' => 'https://x.test/', 'handler' => 'App\\Evil']],
    'a status out of range' => [['method' => 'GET', 'url' => 'https://x.test/', 'status' => 99]],
    'a header value that isn\'t text' => [['method' => 'GET', 'url' => 'https://x.test/', 'headers' => ['x' => [['nested']]]]],
    'a body with two forms' => [['method' => 'GET', 'url' => 'https://x.test/', 'body' => ['text' => 'a', 'base64' => 'YQ==']]],
    'a failed connection with a status' => [['method' => 'GET', 'url' => 'https://x.test/', 'status' => 200, 'connection_failed' => 'x']],
    'a method that isn\'t a token' => [['method' => 'GET /x', 'url' => 'https://x.test/']],
    'more answers than the cap' => array_fill(0, ReplayGuard::MAX_HTTP_FAKES + 1, ['method' => 'GET', 'url' => 'https://x.test/']),
];
foreach ($shapes as $what => $list) {
    $check(ReplayGuard::decodeHttpFakes(base64_encode((string) json_encode($list))) === null, 'http fakes: refused, '.$what);
}
$check(ReplayGuard::decodeHttpFakes(str_repeat('A', ReplayGuard::MAX_HTTP_FAKES_BYTES + 4)) === null, 'http fakes: refused over the size cap');
$queue = $answers;
$check(ReplayGuard::nextHttpFake($queue, 'post', 'https://hooks.test/in') === $answers[0], 'http fakes: the next answer for the same method and URL');
$check(ReplayGuard::nextHttpFake($queue, 'GET', 'https://elsewhere.test/') === null, 'http fakes: another URL is a stray request');
$check(ReplayGuard::nextHttpFake($queue, 'GET', 'https://down.test/') === null, 'http fakes: an answer is used once, in order');
$check($queue === [], 'http fakes: every answer was taken');

$check(ReplayGuard::parseActAs('web:42') === ['web', '42'], 'act-as: guard and id');
$check(ReplayGuard::parseActAs('api:01HZX-uuid') === ['api', '01HZX-uuid'], 'act-as: string ids');
foreach (['', 'web', ':1', 'web:', 'we b:1', str_repeat('g', 65).':1'] as $bad) {
    $check(ReplayGuard::parseActAs($bad) === null, 'act-as: malformed '.var_export($bad, true));
}

// X-Cognate-Replay-Config: secret keys are refused, by name.
foreach (['app.key', 'app.previous_keys', 'app.previous_keys.0', 'APP.KEY', 'database.connections.pgsql.password', 'mail.mailers.smtp.password',
    'services.billing.secret', 'services.billing.webhook_secret', 'services.maps.api_key', 'services.maps.apikey', 'services.git.private_key',
    'services.slack.notifications.bot_user_oauth_token', 'cache.stores.redis.token', 'services.cloud.credentials', 'sentry.dsn',
    'services.signer.passphrase', 'hashing.salt', 'services.keys', 'filesystems.disks.s3.key', 'services.x.tokens.1'] as $secretKey) {
    $check(ReplayGuard::isSecretConfigKey($secretKey), 'config: '.$secretKey.' is a secret key');
}
foreach (['app.env', 'app.debug', 'app.locale', 'auth.password_timeout', 'auth.passwords.users.expire', 'session.lifetime', 'services.billing.enabled',
    'app.name', 'cache.default', 'queue.connections.sync.driver', 'services.x.tokens_enabled'] as $plainKey) {
    $check(! ReplayGuard::isSecretConfigKey($plainKey), 'config: '.$plainKey.' is not a secret key');
}
$check(ReplayGuard::secretConfigKeyIn('services.billing', ['enabled' => true, 'secret' => 'x']) === 'services.billing.secret', 'config: a secret key inside an array value is found');
$check(ReplayGuard::secretConfigKeyIn('services.billing', ['enabled' => true]) === null, 'config: an array value without secrets is fine');

[$problem, $overrides] = ReplayGuard::parseConfig('{"app.env":"demo","features.flags":["a","b"],"app.debug":false}');
$check($problem === null && $overrides === ['app.env' => 'demo', 'features.flags' => ['a', 'b'], 'app.debug' => false], 'config header: an object of keys is applied');
$check(ReplayGuard::parseConfig('{}') === [null, []], 'config header: an empty object changes nothing');
foreach (['not json', '["app.env"]', '"demo"', '{"":1}', '{"app..env":1}', '{"app env":1}', '{".app":1}', '{"app.key":"base64:x"}',
    '{"services.billing":{"secret":"x"}}', '{"database.connections.pgsql.password":"x"}', '{"app.previous_keys":[]}'] as $badConfig) {
    [$problem] = ReplayGuard::parseConfig($badConfig);
    $check(is_string($problem), 'config header: refused '.$badConfig);
}

// The config changes the recorder captures: what the test changed since boot.
$bootConfig = [
    'app' => ['env' => 'testing', 'debug' => false, 'key' => 'base64:boot', 'providers' => ['A', 'B']],
    'services' => ['billing' => ['enabled' => false, 'secret' => 'boot'], 'maps' => ['zoom' => 3, 'style' => 'plain']],
    'database' => ['default' => 'sqlite', 'connections' => ['sqlite' => ['database' => ':memory:']]],
    'features' => ['flags' => ['a']],
];
$boot = RecordRequests::configLeaves($bootConfig);
$check($boot['app.env'] === 'testing' && $boot['app.providers'] === ['A', 'B'] && ! isset($boot['app']), 'record: config leaves by dot key, a list is one leaf');
$check(RecordRequests::configChanges($boot, $bootConfig) === [], 'record: nothing changed, nothing recorded');
$nowConfig = $bootConfig;
$nowConfig['app']['env'] = 'demo';
$nowConfig['app']['providers'][] = 'C';
$nowConfig['services']['billing']['secret'] = 'changed';
$nowConfig['services']['maps'] = ['zoom' => 3];
$nowConfig['database']['connections']['sqlite']['database'] = 'other.sqlite';
$nowConfig['features']['flags'] = [static fn () => true];
$nowConfig['extra'] = ['on' => true];
$changes = RecordRequests::configChanges($boot, $nowConfig);
$check(($changes['set'] ?? null) === ['app.env' => 'demo', 'app.providers' => ['A', 'B', 'C'], 'extra.on' => true, 'services.maps' => ['zoom' => 3]],
    'record: changed and added leaves are set; a removed leaf carries its parent whole; '.json_encode($changes['set'] ?? null));
$check(($changes['secret'] ?? null) === ['services.billing.secret'], 'record: a secret key is recorded by name only');
$check(! str_contains((string) json_encode($changes), 'changed'), 'record: a secret value never reaches the recording');
$check(($changes['dropped'] ?? null) === ['database.connections.sqlite.database'], 'record: database keys are not carried');
$check(($changes['unreplayable'] ?? null) === ['features.flags'], 'record: a value that is not plain data is not carried');

// What a deferred provider merges when a test first resolves it is no change: the baseline takes
// it from a fresh app with the deferred providers loaded, and a test that never loaded the
// provider hasn't removed it.
[$withDeferred, $optional] = RecordRequests::baseline($bootConfig, ['repl.aliases' => ['x', 'y'], 'repl.trust' => false, 'app.env' => 'deferred', 'features.flags.0' => 'z']);
$check($optional === ['repl.aliases' => true, 'repl.trust' => true] && $withDeferred['app.env'] === 'testing', 'record: the baseline takes only the leaves the deferred providers add ('.json_encode($optional).')');
$loaded = $bootConfig + ['repl' => ['aliases' => ['x', 'y'], 'trust' => false]];
$check(RecordRequests::configChanges($withDeferred, $loaded, $optional) === [], 'record: a deferred provider\'s config, as it merged it, is no change');
$check(RecordRequests::configChanges($withDeferred, $bootConfig, $optional) === [], 'record: a deferred provider the test never loaded is no removal');
$loaded['repl']['trust'] = true;
$check((RecordRequests::configChanges($withDeferred, $loaded, $optional)['set'] ?? null) === ['repl.trust' => true], 'record: a test\'s change to a deferred provider\'s key is recorded');

// The app's own paths travel as tokens; an absolute path elsewhere is recorded by name only.
$shop = $tmp.'/shop';
$pathConfig = $bootConfig;
$pathConfig['filesystems'] = ['disks' => ['local' => ['root' => $shop.'/storage/shop-7/app/'], 'exports' => ['root' => $shop.'/exports']]];
$pathConfig['view'] = ['paths' => [$shop.'/resources/views', 'relative/views'], 'cache_dir' => $tmp.'/elsewhere/views'];
$pathConfig['session'] = ['path' => '/', 'prefix' => '/cognate-no-such-root-dir/x'];
$pathChanges = RecordRequests::configChanges($boot, $pathConfig, [], [$shop.'/storage'], [$shop]);
$check(($pathChanges['set'] ?? null) === [
    'filesystems.disks.exports.root' => '{base_path}/exports',
    'filesystems.disks.local.root' => '{storage_path}/shop-7/app/',
    'session.path' => '/',
    'session.prefix' => '/cognate-no-such-root-dir/x',
    'view.paths' => ['{base_path}/resources/views', 'relative/views'],
], 'record: a path in the storage or base path becomes a token, a URL path stays ('.json_encode($pathChanges['set'] ?? null).')');
$check(($pathChanges['paths'] ?? null) === ['view.cache_dir'] && ! str_contains((string) json_encode($pathChanges), 'elsewhere'), 'record: an absolute path outside the app is recorded by name only');
$check(ReplayGuard::portableConfigValue('x', ['a' => [$tmp.'/elsewhere']], [], [$shop]) === [null, 'x.a.0'], 'config: the outside path is found inside an array');
$check(ReplayGuard::isAbsolutePath($tmp) && ReplayGuard::isAbsolutePath('C:\\data') && ReplayGuard::isAbsolutePath('d:/data'), 'config: absolute file system paths');
foreach (['/', '/cognate-no-such-root-dir/v1', '//cdn.test/a.css', 'relative/x', '{storage_path}/x', '/./x', ''] as $notPath) {
    $check(! ReplayGuard::isAbsolutePath($notPath), 'config: not an absolute file system path: '.json_encode($notPath));
}
$local = ReplayGuard::localConfigValue(['root' => '{storage_path}/shop-7/app/', 'views' => ['{base_path}/resources/views', '{base_path}'], 'url' => 'https://x.test/{base_path}', 'n' => 3], '/srv/copy/storage/', '/srv/copy');
$check($local === ['root' => '/srv/copy/storage/shop-7/app/', 'views' => ['/srv/copy/resources/views', '/srv/copy'], 'url' => 'https://x.test/{base_path}', 'n' => 3], 'config: each token takes the target\'s own path');
[$problem] = ReplayGuard::parseConfig((string) json_encode(['view.cache_dir' => $tmp.'/elsewhere']));
$check(is_string($problem) && str_contains($problem, 'absolute path'), 'config header: an absolute path is refused');
[$problem] = ReplayGuard::parseConfig((string) json_encode(['disks' => ['a' => ['root' => [$tmp]]]]));
$check(is_string($problem) && str_contains($problem, 'disks.a.root.0'), 'config header: an absolute path inside an array is refused');
[$problem, $overrides] = ReplayGuard::parseConfig('{"filesystems.disks.local.root":"{storage_path}/shop-7/app/","session.path":"/"}');
$check($problem === null && count($overrides) === 2, 'config header: tokens and URL paths are accepted');

// The exception a recorded response carries, with what it wraps.
$inner = new RuntimeException('Vite manifest not found at: /work/app/public/build/manifest.json');
$outer = new ErrorException('Vite manifest not found at: /work/app/public/build/manifest.json (View: /work/app/resources/views/page.blade.php)', 0, 1, '/work/app/resources/views/page.blade.php', 20, $inner);
$described = RecordRequests::describeThrowable($outer, '/work/app/');
$check($described['class'] === 'ErrorException' && $described['file'] === 'resources/views/page.blade.php' && $described['line'] === 20, 'record: the exception\'s class, file (relative to the app) and line');
$check(($described['previous'][0]['class'] ?? null) === 'RuntimeException' && str_starts_with($described['previous'][0]['message'] ?? '', 'Vite manifest not found at: '), 'record: the exceptions it wraps');

// Workspace never copies replay markers out of a source tree; it takes the built assets.
$source = $tmp.'/source-app';
mkdir($source.'/public/build/assets', 0777, true);
file_put_contents($source.'/artisan', "<?php\n");
file_put_contents($source.'/public/index.php', "<?php\n");
file_put_contents($source.'/public/build/manifest.json', "{}\n");
file_put_contents($source.'/public/build/assets/app.js', "\n");
file_put_contents($source.'/public/hot', "http://localhost:5173\n");
foreach ([ReplayGuard::MARKER, ReplayGuard::WORKDIR_MARKER, Workspace::MARKER] as $name) {
    file_put_contents($source.'/'.$name, "{}\n");
}
$copy = new Workspace($source, $tmp.'/copy-work', [], DiffCommand::WORKDIR_MARKER, DiffCommand::DATABASE);
$copy->prepare(false);
$check(is_file($copy->appDir.'/artisan'), 'workspace: the app is copied');
foreach ([ReplayGuard::MARKER, ReplayGuard::WORKDIR_MARKER, Workspace::MARKER] as $name) {
    $check(! file_exists($copy->appDir.'/'.$name), 'workspace: '.$name.' is never copied');
}
$check(is_file($tmp.'/copy-work/'.ReplayGuard::WORKDIR_MARKER), 'workspace: the work directory gets its own marker');
$check(is_file($copy->appDir.'/database/cognate-diff.sqlite'), 'workspace: the copy gets its own SQLite file');
$check(is_file($copy->appDir.'/public/build/manifest.json') && is_file($copy->appDir.'/public/build/assets/app.js'), 'workspace: the built assets (public/build) are copied');
$check(! file_exists($copy->appDir.'/public/hot'), 'workspace: public/hot (the Vite dev server) is not copied');

// Smoke requests to routes with parameters: the path from the values the seeded copy gave.
$check(SmokePath::build('notes/{note}', ['note' => '7']) === ['/notes/7', null], 'smoke path: a bound model\'s key fills its parameter');
$check(SmokePath::build('posts/{post}/comments/{comment}', ['post' => 'my post', 'comment' => '3']) === ['/posts/my%20post/comments/3', null], 'smoke path: values are encoded like rawurlencode()');
$check(SmokePath::build('archive/{year}/{month?}', ['year' => '2026']) === ['/archive/2026', null], 'smoke path: an optional parameter without a value is left out');
$check(SmokePath::build('orders/{status}', ['status' => 'paid'], ['status' => 'paid|open']) === ['/orders/paid', null], 'smoke path: a value its where() accepts');
foreach ([
    ['notes/{id}', [], [], 'no value for {id}'],
    ['notes/{note}', ['note' => ''], [], 'would be empty'],
    ['orders/{status}', ['status' => 'x'], ['status' => 'paid|open'], 'does not match'],
    ['a/{x?}/b', [], [], 'comes before b'],
    ['a/{x?}.json', [], [], 'shares its segment'],
] as [$uri, $values, $wheres, $why]) {
    [$path, $reason] = SmokePath::build($uri, $values, $wheres);
    $check($path === null && str_contains((string) $reason, $why), 'smoke path: no request for '.$uri.' ('.$reason.')');
}
// A parameter whose value the smoke run looked for and couldn't find: its problem is the reason.
$problem = '{invoice}: no App\Models\Invoice row in the seeded database';
$check(SmokePath::build('billing/{invoice}/pdf', [], [], ['invoice' => $problem]) === [null, $problem], 'smoke path: the smoke run\'s problem with a parameter is the reason');
$check(SmokePath::build('billing/{invoice}/{tab?}', ['invoice' => '4'], [], ['tab' => 'unused']) === ['/billing/4', null], 'smoke path: a problem with an optional parameter leaves it out');

// SmokeInput: rules as Laravel's parser reads them, and the input built from them.
$check(SmokeInput::parse('max:40') === ['Max', ['40']] && SmokeInput::parse('date_format:Y-m-d H:i') === ['DateFormat', ['Y-m-d H:i']], 'smoke input: a rule\'s name in StudlyCase and its parameters');
$check(SmokeInput::parse('in:"draft","sent"') === ['In', ['draft', 'sent']] && SmokeInput::parse('regex:/^a,b$/') === ['Regex', ['/^a,b$/']], 'smoke input: quoted parameters, and a regex kept whole');
$rulesOf = static function (array $rules): array {
    $out = [];
    foreach ($rules as $field => $list) {
        foreach (explode('|', $list) as $rule) {
            $out[$field][] = SmokeInput::parse($rule);
        }
    }

    return $out;
};
$lookups = [];
$lookup = static function (string $kind, string $table, string $column, ?string $value) use (&$lookups): mixed {
    $lookups[] = $kind.' '.$table.'.'.$column.($value !== null ? '='.$value : '');

    return match ($kind) {
        'exists' => $table === 'shelves' ? 7 : null,
        'taken' => $value === 'smoke' || $value === 'smoke@example.com',
        default => null,
    };
};
[$input, $problems] = SmokeInput::build($rulesOf([
    'title' => 'required|string|min:8|max:20',
    'code' => 'required|alpha_dash|unique:books,code',
    'email' => 'required|email|unique:readers',
    'pages' => 'required|integer|min:12|max:900',
    'price' => 'nullable|decimal:2|gt:3',
    'shelf_id' => 'required|exists:shelves,id',
    'format' => 'required|in:paper,ebook',
    'public' => 'boolean',
    'terms' => 'accepted',
    'published_on' => 'required|date|after:1999-12-31',
    'tags' => 'required|array|min:2',
    'authors.*.name' => 'required|string|max:3',
    'isbn' => 'nullable|regex:/^[0-9]{13}$/',
    'cover' => 'nullable|image',
    'secret' => 'required|confirmed|min:6',
    'banned' => 'prohibited',
]), $lookup, true);
$check($problems === [], 'smoke input: every needed field has a value ('.json_encode($problems).')');
$check(is_array($input) && $input['title'] === 'smokexxx' && $input['code'] === 'smoke-2' && $input['email'] === 'smoke2@example.com', 'smoke input: text padded to `min`, a taken `unique` value moved on ('.json_encode([$input['title'] ?? null, $input['code'] ?? null, $input['email'] ?? null]).')');
$check(($input['pages'] ?? null) === 12 && ($input['price'] ?? null) === '4.00' && ($input['shelf_id'] ?? null) === 7 && ($input['format'] ?? null) === 'paper', 'smoke input: numbers within their bounds, `decimal` places, the `exists` row, the first `in` choice');
$check(($input['public'] ?? null) === true && ($input['terms'] ?? null) === true && ($input['published_on'] ?? null) === '2000-01-03', 'smoke input: booleans and `accepted` as JSON true, a fixed date past its `after` bound');
$check(($input['tags'] ?? null) === ['smoke', 'smoke'] && ($input['authors'] ?? null) === [['name' => 'smo']], 'smoke input: a list of `min` elements, a wildcard field as one element');
$check(! array_key_exists('isbn', $input ?? []) && ! array_key_exists('cover', $input ?? []) && ! array_key_exists('banned', $input ?? []), 'smoke input: an optional regex or file field and a prohibited one are left out');
$check(($input['secret'] ?? null) === 'smokex' && ($input['secret_confirmation'] ?? null) === 'smokex', 'smoke input: `confirmed` adds its confirmation');
$check(in_array('taken books.code=smoke', $lookups, true) && in_array('exists shelves.id', $lookups, true), 'smoke input: `unique` and `exists` read the database ('.json_encode($lookups).')');
[$form] = SmokeInput::build($rulesOf(['n' => 'required|integer|between:3,5', 'on' => 'required|boolean']), $lookup, false);
$check($form === ['n' => '3', 'on' => '1'], 'smoke input: a form or query string sends text ('.json_encode($form).')');
[$none, $why] = SmokeInput::build($rulesOf(['avatar' => 'required|image', 'site' => 'required|active_url', 'room' => 'required|exists:rooms,id']), $lookup, true);
$check($none === null && count($why) === 3 && str_contains($why[0], 'uploaded file') && str_contains($why[1], 'DNS') && str_contains($why[2], 'no row in rooms'), 'smoke input: no input when a needed field can\'t have a value ('.json_encode($why).')');
[$after] = SmokeInput::build($rulesOf(['due' => 'required|date_format:d.m.Y|after:2030-05-01']), $lookup, true);
$check($after === ['due' => '02.05.2030'], 'smoke input: a date past a later `after` bound, in its `date_format` ('.json_encode($after).')');
[$enum] = SmokeInput::build(['size' => [['Required', []], ['Enum', ['2', '4']], ['EnumInt', []]], 'kind' => [['Enum', ['a']]]], $lookup, true);
$check($enum === ['size' => 2, 'kind' => 'a'], 'smoke input: an enum\'s first allowed case, a number for an int-backed one in JSON');

// SmokeSource: the lookups of a plain parameter in an action's source.
$source = <<<'PHP'
    public function show(Request $request, string $shelf, string $code): View
    {
        $row = Shelf::findOrFail($shelf);
        $book = Catalog\Book::query()->with('author')->where('code', $code)->first();
        $other = Book::where('isbn', '=', $code)->first();
        $skip = Book::where('title', $codeName)->first();
        return $this->render($request, $code, 'full');
    }
PHP;
$hits = SmokeSource::scan($source, 'shelf');
$check($hits === [['name' => 'Shelf', 'column' => null, 'line' => 3]], 'smoke source: findOrFail() of a parameter is a lookup by key ('.json_encode($hits).')');
$hits = SmokeSource::scan($source, 'code');
$check(array_map(static fn (array $h): string => $h['name'].'.'.$h['column'], $hits) === ['Catalog\\Book.code', 'Book.isbn'], 'smoke source: where(\'column\', $code) through a chain, and with \'=\' ('.json_encode($hits).')');
$check(SmokeSource::delegations($source, 'code') === [['render', 1]], 'smoke source: a parameter handed to one of the class\'s methods, by position');
[$ns, $uses] = SmokeSource::imports("<?php\nnamespace Library\\Http;\n\nuse Library\\Models\\Shelf;\nuse Library\\Models as Catalog;\n");
$check(SmokeSource::resolve('Shelf', $ns, $uses, null) === 'Library\\Models\\Shelf' && SmokeSource::resolve('Catalog\\Book', $ns, $uses, null) === 'Library\\Models\\Book' && SmokeSource::resolve('Book', $ns, $uses, null) === 'Library\\Http\\Book', 'smoke source: class names resolved through the file\'s namespace and imports');

// RequestBody
$check(RequestBody::formEncode(['a' => 'x y', 'b' => ['c' => '1', 'd' => ['e', 'f']], 'n' => null, 't' => true, 'f' => false]) === 'a=x%20y&b%5Bc%5D=1&b%5Bd%5D%5B0%5D=e&b%5Bd%5D%5B1%5D=f&n=&t=1&f=0', 'body: form encoding with brackets');
$file = $tmp.'/upload.txt';
file_put_contents($file, "hello world\n");
$upload = new class($file) {
    public function __construct(private string $path) {}

    public function getRealPath(): string
    {
        return $this->path;
    }

    public function getClientOriginalName(): string
    {
        return 'notes.txt';
    }

    public function getClientMimeType(): string
    {
        return 'text/plain';
    }
};
$multipart = RequestBody::multipart(['title' => 'T', 'tags' => ['a', 'b']], ['file' => $upload]);
$check(str_starts_with($multipart['content_type'], 'multipart/form-data; boundary=cognate-diff-'), 'body: multipart content type');
$check(str_contains($multipart['body'], 'name="tags[1]"') && str_contains($multipart['body'], "filename=\"notes.txt\"\r\nContent-Type: text/plain\r\n\r\nhello world\n\r\n"), 'body: multipart fields and file');
$check(($multipart['files'][0]['sha256'] ?? null) === hash('sha256', "hello world\n") && ($multipart['files'][0]['readable'] ?? null) === true, 'body: multipart file metadata');

// DiffCommand::parse
$parsed = DiffCommand::parse(['record', '/app', '--work-dir', '/w', '--test-env', 'DB_PORT=55433', '--run-tests=vendor/bin/phpunit --stop-on-failure', '--quiet']);
$check($parsed['command'] === 'record' && $parsed['positional'] === ['/app'] && $parsed['test_env'] === ['DB_PORT' => '55433'] && $parsed['quiet'] === true, 'cli: record options');
$check(DiffCommand::parse(['copy', '/w', 'broken'])['positional'] === ['/w', 'broken'], 'cli: copy');
$smokeOptions = DiffCommand::parse(['smoke', '/w', '--no-seed', '--test-env', 'DB_PORT=1']);
$check($smokeOptions['command'] === 'smoke' && $smokeOptions['positional'] === ['/w'] && $smokeOptions['seed'] === false && $smokeOptions['test_env'] === ['DB_PORT' => '1'], 'cli: smoke');
$check(DiffCommand::parse(['record', '/a', '--smoke'])['smoke'] === true && DiffCommand::parse(['record', '/a'])['smoke'] === false, 'cli: record --smoke');
$check(DiffCommand::parse(['smoke', '/w', '--prepare', 'library:stock --shelves=2', '--prepare=library:catalog'])['prepare'] === ['library:stock --shelves=2', 'library:catalog'], 'cli: smoke --prepare, repeatable');
foreach ([[], ['record'], ['smoke'], ['smoke', '/a', '/b'], ['copy', '/w'], ['copy', '/w', '../x'], ['record', '/a', '--test-env', 'NOEQUALS'], ['record', '/a', '--vendor', 'maybe'], ['other', '/a'], ['smoke', '/w', '--prepare', '  ']] as $bad) {
    $threw = false;
    try {
        DiffCommand::parse($bad);
    } catch (InvalidArgumentException) {
        $threw = true;
    }
    $check($threw, 'cli: rejects '.json_encode($bad));
}

// A forced <env> in phpunit.xml wins over --test-env: record names such keys in a warning.
$forcedApp = $tmp.'/forced-app';
mkdir($forcedApp, 0777, true);
file_put_contents($forcedApp.'/phpunit.xml', '<?xml version="1.0"?><phpunit><php><env name="DB_DATABASE" value="ledger_testing" force="true"/><env name="DB_PORT" value="6543"/><env name="MAIL_MAILER" value="array" force="false"/></php></phpunit>');
$check(DiffCommand::phpunitForcedEnv($forcedApp) === ['DB_DATABASE'], 'cli: phpunit.xml\'s forced env names');
$check(DiffCommand::phpunitForcedEnv($tmp.'/no-such-app') === [], 'cli: no phpunit.xml, nothing forced');

// Package discovery: an older brf-tech/cognate-laravel locked by the app has no Diff provider in
// installed.json, and recording would silently never start.
$installedApp = $tmp.'/installed-app';
mkdir($installedApp.'/vendor/composer', 0777, true);
$installedJson = static fn (array $providers): string => (string) json_encode(['packages' => [
    ['name' => 'laravel/framework', 'version' => 'v13.0.0'],
    ['name' => 'brf-tech/cognate-laravel', 'version' => '0.0.1', 'extra' => ['laravel' => ['providers' => $providers]]],
]]);
file_put_contents($installedApp.'/vendor/composer/installed.json', $installedJson(['Cognate\\Audit\\LazyLoadingServiceProvider']));
$check(! DiffCommand::discoversProvider($installedApp), 'setup: a stale brf-tech/cognate-laravel entry without the Diff provider is detected');
file_put_contents($installedApp.'/vendor/composer/installed.json', $installedJson(['Cognate\\Audit\\LazyLoadingServiceProvider', 'Cognate\\Diff\\DiffServiceProvider']));
$check(DiffCommand::discoversProvider($installedApp), 'setup: a current brf-tech/cognate-laravel entry registers the Diff provider');
$check(! DiffCommand::discoversProvider($tmp.'/no-such-app'), 'setup: no vendor/ means no provider');

// Clean up our own temporary directory (created above, under the system temp dir).
$remove = static function (string $dir) use (&$remove, $tmp): void {
    if (! str_starts_with($dir, $tmp)) {
        return;
    }
    foreach (array_diff(scandir($dir) ?: [], ['.', '..']) as $entry) {
        $path = $dir.'/'.$entry;
        is_dir($path) && ! is_link($path) ? $remove($path) : unlink($path);
    }
    rmdir($dir);
};
$remove($tmp);

fwrite(STDOUT, $failures === 0 ? "\nall cognate-diff unit checks passed\n" : "\n{$failures} cognate-diff unit checks failed\n");
exit($failures === 0 ? 0 : 1);
