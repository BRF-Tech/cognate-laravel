<?php

declare(strict_types=1);

/*
 * php-facts tests.
 *
 *  1. Unit checks of the parts that need no Laravel: the .env builder, the lazy-loading
 *     log summary, and the work-copy rules (what is copied, what never is).
 *  2. The golden test: `cognate-facts` on php/tests/fixtures/app (copy, composer install,
 *     composer require of brf-tech/cognate-laravel from this checkout, PHPStan + Larastan,
 *     migrate, route:list, model:show, the fixture's test suite with lazy-loading
 *     recording), compared with php/tests/golden/fixture-app.json after removing what
 *     changes between runs (time, paths, durations, the PHP patch version).
 *  3. The same analysis at PHPStan level max (with --in-place on the work copy) must give
 *     the same type facts: inference doesn't depend on the level.
 *
 * Needs network for Composer on the first run. Environment:
 *   COGNATE_UPDATE_GOLDEN=1   rewrite the golden file instead of comparing
 *   COGNATE_TEST_WORK_DIR     work directory (default: <tmp>/cognate-facts-test-<php version>)
 */

use Cognate\Audit\Facts\EnvFile;
use Cognate\Audit\Facts\RouteMiddleware;
use Cognate\Audit\Facts\Workspace;
use Cognate\Audit\LazyLoadingRecorder;

spl_autoload_register(static function (string $class): void {
    if (str_starts_with($class, 'Cognate\\')) {
        $file = __DIR__.'/../src/'.str_replace('\\', '/', substr($class, strlen('Cognate\\'))).'.php';
        if (is_file($file)) {
            require $file;
        }
    }
});

$root = dirname(__DIR__, 2);
$failures = 0;

$check = static function (bool $ok, string $what) use (&$failures): void {
    fwrite(STDOUT, ($ok ? 'ok   ' : 'FAIL ').$what."\n");
    if (! $ok) {
        $failures++;
    }
};

$tmp = rtrim(sys_get_temp_dir(), '/').'/cognate-facts-unit-'.getmypid().'-'.bin2hex(random_bytes(3));
mkdir($tmp, 0777, true);

// 1a. EnvFile
$env = EnvFile::build(implode("\n", [
    'APP_NAME=Demo',
    'APP_KEY=base64:not-the-real-one',
    'DB_PASSWORD=example-db-password',
    'STRIPE_SECRET="sk_example_value"',
    'MAIL_FROM_ADDRESS=hello@example.test',
    '# a comment',
    'VITE_APP_NAME="${APP_NAME}"',
]), '/work/app/database/cognate-facts.sqlite');
$check(! str_contains($env['contents'], 'example-db-password') && ! str_contains($env['contents'], 'sk_example_value'), 'env: values of secret-looking keys are not carried over');
$check($env['blanked'] === 2, 'env: two values blanked');
$check(str_contains($env['contents'], "\nAPP_NAME=Demo\n") && str_contains($env['contents'], "\nMAIL_FROM_ADDRESS=hello@example.test\n"), 'env: other example values are kept');
$check(str_contains($env['contents'], 'VITE_APP_NAME="${APP_NAME}"'), 'env: interpolation is left to dotenv');
$check(preg_match('#^APP_KEY=base64:[A-Za-z0-9+/]{43}=$#m', $env['contents']) === 1 && ! str_contains($env['contents'], 'not-the-real-one'), 'env: APP_KEY is a fresh random key');
$check(str_contains($env['contents'], "\nDB_CONNECTION=sqlite\n") && str_contains($env['contents'], "\nDB_DATABASE=/work/app/database/cognate-facts.sqlite\n"), 'env: database is the work copy\'s SQLite file');
$check(str_contains($env['contents'], "\nQUEUE_CONNECTION=sync\n") && str_contains($env['contents'], "\nMAIL_MAILER=array\n"), 'env: queue and mail stay local');

// 1b. LazyLoadingRecorder::summarize
$log = $tmp.'/lazy.jsonl';
file_put_contents($log, implode("\n", [
    '{"event":"recording","pid":1}',
    '{"model":"App\\\\Models\\\\Post","relation":"author","file":"app/A.php","line":3}',
    '{"model":"App\\\\Models\\\\Post","relation":"author","file":"app/A.php","line":3}',
    '{"model":"App\\\\Models\\\\Post","relation":"author","file":"app/B.php","line":9}',
    '{"model":"App\\\\Models\\\\User","relation":"posts","file":null,"line":null}',
    '{"event":"recording","pid":2}',
    'not json',
    '',
]));
$summary = LazyLoadingRecorder::summarize($log);
$check($summary['recording_processes'] === 2 && $summary['lines'] === 5 && $summary['invalid_lines'] === 1, 'lazy loading: markers, records and invalid lines are counted apart');
$check($summary['violations'] === [
    ['model' => 'App\\Models\\Post', 'relation' => 'author', 'count' => 3, 'sites' => [
        ['file' => 'app/A.php', 'line' => 3, 'count' => 2],
        ['file' => 'app/B.php', 'line' => 9, 'count' => 1],
    ]],
    ['model' => 'App\\Models\\User', 'relation' => 'posts', 'count' => 1, 'sites' => [
        ['file' => null, 'line' => null, 'count' => 1],
    ]],
], 'lazy loading: one entry per model and relation, with call sites');
$check(LazyLoadingRecorder::summarize($tmp.'/missing.jsonl')['recording_processes'] === 0, 'lazy loading: a missing log means nothing was recorded');

// 1b2. RouteMiddleware: middleware_expanded only when every group and alias is resolved.
$reason = RouteMiddleware::kernel(static function (): void {
    throw new RuntimeException('an afterResolving hook failed');
});
$check(is_string($reason) && str_contains($reason, 'RuntimeException') && ! str_contains($reason, 'hook failed'), 'middleware: a kernel that throws leaves every route without middleware_expanded, and says why (the class, not the message)');
$check(RouteMiddleware::kernel(static fn () => null) === null, 'middleware: a kernel that builds expands');
$router = static fn (array $gathered): object => new class($gathered)
{
    public function __construct(private array $gathered)
    {
    }

    public function gatherRouteMiddleware(object $route): array
    {
        return $this->gathered;
    }
};
$route = new stdClass;
$check(RouteMiddleware::expand($router(['Illuminate\\Routing\\Middleware\\ThrottleRequests:api', static fn () => null]), $route) === ['Illuminate\\Routing\\Middleware\\ThrottleRequests:api', 'Closure'], 'middleware: resolved classes and closures are expanded');
$check(RouteMiddleware::expand($router(['web']), $route) === null, 'middleware: an unresolved group leaves the route without middleware_expanded');
$check(RouteMiddleware::expand($router(['throttle:60,1']), $route) === null, 'middleware: an unresolved alias leaves the route without middleware_expanded');
$check(RouteMiddleware::expand(new class
{
    public function gatherRouteMiddleware(object $route): array
    {
        throw new RuntimeException('no');
    }
}, $route) === null, 'middleware: a router that throws leaves the route without middleware_expanded');

// 1c. Workspace
$source = $tmp.'/source';
$files = [
    'artisan' => '<?php',
    'composer.json' => '{}',
    '.env' => 'APP_KEY=real',
    '.env.production' => 'DB_PASSWORD=real',
    '.env.example' => "APP_NAME=Unit\nAWS_SECRET_ACCESS_KEY=example\n",
    'auth.json' => '{"http-basic":{}}',
    'app/Models/User.php' => '<?php',
    'Modules/Blog/app/Models/Post.php' => '<?php',
    'Modules/Blog/vendor/x.php' => '<?php',
    'storage/logs/laravel.log' => 'log',
    'node_modules/pkg/index.js' => '',
    'bootstrap/cache/config.php' => '<?php return [];',
    'bootstrap/cache/.gitignore' => '*',
    'database/database.sqlite' => 'data',
    'vendor/autoload.php' => '<?php',
    '.git/HEAD' => 'ref',
];
foreach ($files as $path => $contents) {
    @mkdir(dirname($source.'/'.$path), 0777, true);
    file_put_contents($source.'/'.$path, $contents);
}
@symlink($tmp, $source.'/outside-link');
$workspace = new Workspace($source, $tmp.'/work');
$workspace->prepare(false);
$app = $tmp.'/work/app';
$copied = static fn (string $path): bool => file_exists($app.'/'.$path) || is_link($app.'/'.$path);
$check($copied('app/Models/User.php') && $copied('Modules/Blog/app/Models/Post.php') && $copied('bootstrap/cache/.gitignore'), 'workspace: app code is copied');
$never = ['.env.production', '.env.example', 'auth.json', 'storage/logs/laravel.log', 'node_modules', 'bootstrap/cache/config.php', 'database/database.sqlite', 'vendor', '.git', 'Modules/Blog/vendor', 'outside-link'];
$check(array_filter($never, $copied) === [], 'workspace: never copied: '.implode(', ', $never));
$generated = (string) @file_get_contents($app.'/.env');
$check(! str_contains($generated, 'APP_KEY=real') && ! str_contains($generated, 'DB_PASSWORD=real') && str_contains($generated, 'APP_NAME=Unit') && ! str_contains($generated, 'AWS_SECRET_ACCESS_KEY=example'), 'workspace: .env is generated from .env.example, not copied');
$check(is_dir($app.'/storage/framework/views') && is_file($app.'/'.Workspace::DATABASE), 'workspace: storage skeleton and SQLite file exist');
@mkdir($tmp.'/foreign', 0777, true);
file_put_contents($tmp.'/foreign/keep.txt', 'not ours');
try {
    (new Workspace($source, $tmp.'/foreign'))->prepare(false);
    $check(false, 'workspace: refuses a non-empty directory it did not create');
} catch (RuntimeException) {
    $check(true, 'workspace: refuses a non-empty directory it did not create');
}
try {
    (new Workspace($source, $source.'/inside'))->prepare(false);
    $check(false, 'workspace: refuses a work directory inside the app');
} catch (RuntimeException) {
    $check(! file_exists($source.'/inside'), 'workspace: refuses a work directory inside the app');
}

// 2. Golden test on the fixture app
$work = getenv('COGNATE_TEST_WORK_DIR') ?: rtrim(sys_get_temp_dir(), '/').'/cognate-facts-test-'.PHP_MAJOR_VERSION.PHP_MINOR_VERSION;
$out = $work.'-out/php-facts.json';
$bin = $root.'/php/bin/cognate-facts';

$run = static function (array $args): int {
    $process = proc_open([PHP_BINARY, ...$args], [0 => ['file', '/dev/null', 'r'], 1 => STDOUT, 2 => STDERR], $pipes);
    if (! is_resource($process)) {
        return 255;
    }

    return proc_close($process);
};

fwrite(STDOUT, "-- cognate-facts on the fixture app (work dir {$work})\n");
$exit = $run([$bin, $root.'/php/tests/fixtures/app', '--work-dir', $work, '--out', $out, '--run-tests', '--strict']);
$check($exit === 0, 'golden: cognate-facts exits 0 with --strict (exit '.$exit.')');
$facts = is_file($out) ? json_decode((string) file_get_contents($out), true) : null;
$check(is_array($facts), 'golden: the facts file is valid JSON');

if (is_array($facts)) {
    $check($facts['schema'] === 'cognate.php-facts/1', 'golden: schema id');
    $check($facts['errors'] === [], 'golden: no errors');
    $summary = $facts['types']['summary'];
    $sums = ['params' => 0, 'params_mixed' => 0, 'returns' => 0, 'returns_mixed' => 0, 'properties' => 0, 'properties_mixed' => 0, 'functions' => 0];
    foreach ($facts['types']['files'] as $file) {
        foreach ($sums as $key => $value) {
            $sums[$key] = $value + $file[$key];
        }
    }
    $check(array_intersect_key($summary, $sums) == $sums, 'golden: per-file counts add up to the summary');
    $check($facts['lazy_loading']['recorded'] === true && ($facts['lazy_loading']['violations'][0]['relation'] ?? null) === 'author', 'golden: the lazy-loading violation in PostDigest is recorded');
    $label = array_values(array_filter($facts['types']['model_properties'], static fn (array $p): bool => $p['class'] === 'App\\Models\\Tag' && $p['name'] === 'label'))[0] ?? null;
    $check(in_array('database/tenant', $facts['stages']['phpstan']['migration_paths'] ?? [], true) && ($label['known'] ?? false) === true && ($label['type'] ?? null) === 'string', 'golden: Larastan reads the migrations in database/tenant (Tag::$label is string)');
    $legacy = null;
    $ordered = 0;
    foreach ($facts['laravel']['routes'] as $route) {
        if (isset($route['order'])) {
            $ordered++;
        }
        if ($route['uri'] === 'legacy/posts/{id}') {
            $legacy = $route;
        }
    }
    $check(($legacy['wheres']['id'] ?? null) === '[0-9]+' && $ordered === count($facts['laravel']['routes']), 'golden: every route carries its router order, and whereNumber() its constraint');
    $check(($legacy['defaults'] ?? null) === [['source', 'legacy'], ['id', '0']], "golden: a route's defaults() come in the order the route set them");
    $expandedWeb = $expandedApi = null;
    foreach ($facts['laravel']['routes'] as $route) {
        if (in_array('web', $route['middleware'] ?? [], true)) {
            $expandedWeb ??= $route['middleware_expanded'] ?? null;
        }
        if (in_array('api', $route['middleware'] ?? [], true)) {
            $expandedApi ??= $route['middleware_expanded'] ?? null;
        }
    }
    $check(is_array($expandedWeb) && in_array('Illuminate\\Session\\Middleware\\StartSession', $expandedWeb, true), 'golden: a web route\'s middleware_expanded resolves the web group (StartSession)');
    $check(is_array($expandedApi) && in_array('Illuminate\\Routing\\Middleware\\ThrottleRequests:api', $expandedApi, true), 'golden: an api route\'s middleware_expanded shows the throttle throttleApi() puts in the api group');
    $check(($facts['laravel']['providers'] ?? null) === ['App\Providers\AppServiceProvider'], "golden: the app's own service providers, in registration order (packages' left out)");
    $digest = ['class' => 'App\Listeners\QueuePostDigest', 'method' => 'handle', 'queued' => false];
    $check(($facts['laravel']['events']['events']['App\Events\PostPublished'] ?? null) === [$digest, $digest] && ($facts['laravel']['events']['wildcards'] ?? null) === [], "golden: an app event's listeners as the dispatcher holds them (found by discovery and registered with Event::listen(): twice)");

    // Decoded as objects, so `{}` and `[]` stay apart in the golden file.
    $normalized = normalize(json_decode((string) file_get_contents($out)));
    $golden = $root.'/php/tests/golden/fixture-app.json';
    $json = json_encode($normalized, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)."\n";
    if (getenv('COGNATE_UPDATE_GOLDEN') === '1') {
        @mkdir(dirname($golden), 0777, true);
        file_put_contents($golden, $json);
        fwrite(STDOUT, "wrote {$golden}\n");
    } else {
        // A Windows checkout may have CRLF line endings.
        $expected = is_file($golden) ? str_replace("\r\n", "\n", (string) file_get_contents($golden)) : '';
        $same = $expected === $json;
        $check($same, 'golden: matches php/tests/golden/fixture-app.json');
        if (! $same) {
            printDiff($expected, $json);
        }
    }

    // 3. Level max gives the same type facts.
    $levelOut = $work.'-out/php-facts-level-max.json';
    fwrite(STDOUT, "-- the same analysis at PHPStan level max (--in-place on the work copy)\n");
    $exit = $run([$bin, $work.'/app', '--in-place', '--work-dir', $work.'-level-max', '--out', $levelOut, '--level', 'max', '--skip', 'route:list,model:show,lazy_loading', '--quiet']);
    $level = is_file($levelOut) ? json_decode((string) file_get_contents($levelOut), true) : null;
    $check($exit === 0 && is_array($level), 'level max: cognate-facts --in-place --level max runs');
    if (is_array($level)) {
        $check($level['types'] === $facts['types'], 'level max: the type facts are identical to the run without built-in rules');
        $check(is_int($level['stages']['phpstan']['app_errors'] ?? null), 'level max: the app\'s PHPStan errors are counted ('.($level['stages']['phpstan']['app_errors'] ?? '?').')');
    }
}

fwrite(STDOUT, $failures === 0 ? "\nall php-facts tests passed\n" : "\n{$failures} php-facts test(s) failed\n");
exit($failures === 0 ? 0 : 1);

/**
 * Drops what changes between runs and machines.
 */
function normalize(stdClass $facts): stdClass
{
    unset($facts->generated_at, $facts->app_root, $facts->generator->php);
    foreach (get_object_vars($facts->stages) as $stage) {
        unset($stage->seconds, $stage->work_dir, $stage->copied_files, $stage->unchanged_files, $stage->excluded_entries, $stage->command);
    }

    return $facts;
}

function printDiff(string $expected, string $actual): void
{
    $a = explode("\n", $expected);
    $b = explode("\n", $actual);
    $shown = 0;
    for ($i = 0; $i < max(count($a), count($b)) && $shown < 40; $i++) {
        if (($a[$i] ?? null) !== ($b[$i] ?? null)) {
            fwrite(STDOUT, sprintf("  line %d\n    expected: %s\n    actual:   %s\n", $i + 1, $a[$i] ?? '(none)', $b[$i] ?? '(none)'));
            $shown++;
        }
    }
    fwrite(STDOUT, "  (COGNATE_UPDATE_GOLDEN=1 php php/tests/run.php rewrites the golden file)\n");
}
