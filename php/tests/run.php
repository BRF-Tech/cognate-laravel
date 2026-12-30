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
 *  4. An app that doesn't boot (the fixture's COGNATE_FIXTURE_BOOT_FAILS=1): cognate-facts fails
 *     closed, exit 4 and the file marked incomplete.
 *
 * Needs network for Composer on the first run. Environment:
 *   COGNATE_UPDATE_GOLDEN=1   rewrite the golden file instead of comparing
 *   COGNATE_TEST_WORK_DIR     work directory (default: <tmp>/cognate-facts-test-<php version>)
 */

use Cognate\Audit\Facts\EnvFile;
use Cognate\Audit\Facts\FactsCommand;
use Cognate\Audit\Facts\MiddlewareSettings;
use Cognate\Audit\Facts\RouteMiddleware;
use Cognate\Audit\Facts\TenantSchema;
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

$vectors = json_decode(file_get_contents($root.'/tools/vectors/php-request-guard.json'), true, flags: JSON_THROW_ON_ERROR);
foreach ($vectors['discovery'] as $case) {
    $reads = Cognate\Audit\Facts\ForwardReads::inspect($case['source']);
    foreach (['raw', 'headers', 'warn'] as $key) {
        $check($reads[$key] === $case[$key], 'forward '.$case['id'].' '.$key);
    }
}
$check(! Cognate\Audit\Facts\ForwardReads::inspect('// $request->getContent()')['raw'], 'a comment never grants raw access');
$handler = static function ($request) {
    $request->headers->get('Stripe-Signature');

    return $request->getContent();
};
$reads = (new Cognate\Audit\Facts\ForwardReads)->action($handler);
$policy = Cognate\Audit\Facts\ForwardReads::policy([
    (object) ['domain' => 'hooks.example', 'methods' => ['POST'], 'uri' => 'events', 'forward_reads' => (object) $reads],
    (object) ['domain' => null, 'methods' => ['POST'], 'uri' => 'other'],
]);
$check(($policy['headers'] ?? []) === ['stripe-signature'], 'an action supplies its literal header');
$check(($policy['raw'] ?? []) === ['POST //hooks.example/events'], 'raw access stays with its own action');
$paths = static fn (string $key, string $other): array => array_map(static fn (string $uri): object => (object) ['uri' => $uri], [
    'notes/{note}',
    'livewire-'.substr(hash('sha256', $key.'livewire-endpoint'), 0, 8).'/update',
    'files/v1-'.$other.'/{file}',
]);
[$written, $warnings] = Cognate\Audit\Facts\KeyedUris::written($paths('k1', 'a1b2'), $paths('k2', 'a1c3'), 'k1', 'k2');
$check(array_values($written) === ['livewire-@livewire_key@/update', 'files/v1-@app_key@/{file}'], 'a path computed from the app key is written with a placeholder');
$check(count($warnings) === 1 && str_contains($warnings[0], 'files/v1-@app_key@/{file}'), 'an unknown computed path is a warning');
[$written, $warnings] = Cognate\Audit\Facts\KeyedUris::written($paths('k1', 'a'), [], 'k1', 'k2');
$check(array_values($written) === ['livewire-@livewire_key@/update'] && count($warnings) === 1, 'without a second list only Livewire\'s is known');
$check(! Cognate\Audit\Facts\ForwardReads::inspect('$response->getContent();')['raw'], 'a response never grants raw access');

// Rules can establish a file input even when a handler never calls file().
foreach (['file', 'image', 'mimes:jpg,png', 'mimetypes:image/jpeg', 'extensions:jpg', 'dimensions:min_width=2'] as $rule) {
    $source = '$data = $request->validate(["photos.*" => "required|'.$rule.'"]); $data["photos"];';
    $check(Cognate\Audit\Facts\ForwardReads::inspect($source)['upload'], 'nested upload rule '.$rule);
}
foreach (['File::types(["png"])', 'Rule::file()', 'new ImageFile'] as $rule) {
    $source = 'Validator::make($request->all(), ["photo" => ["required", '.$rule.']]); $request["photo"];';
    $check(Cognate\Audit\Facts\ForwardReads::inspect($source)['upload'], 'object upload rule '.$rule);
}
class ForwardPhotoRequest
{
    public function rules(): array
    {
        return ['photo' => ['image']];
    }
}
$scanner = new Cognate\Audit\Facts\ForwardReads;
$photo = static function (ForwardPhotoRequest $input) {
    return $input->photo;
};
$check($scanner->action($photo)['upload'] ?? false, 'form request rules alongside a property read');
$check(! Cognate\Audit\Facts\ForwardReads::inspect('$request->validate(["file" => "string"]);')['upload'], 'a key alone is not an upload rule');
$uncertain = $scanner->action('MissingForwardHandler@handle');
$rules = $scanner->action(static function ($request) {
    return $request->validate($request->rules());
});
foreach ([$uncertain, $rules] as $unknown) {
    $policy = Cognate\Audit\Facts\ForwardReads::policy([
        (object) ['domain' => '{tenant}.example.com', 'methods' => ['POST', 'PUT'], 'uri' => 'a/{x?}', 'forward_reads' => (object) $unknown],
    ]);
    $check(($policy['uploads'] ?? []) === ['POST|PUT //{tenant}.example.com/a/{x?}']
        && str_contains(implode(' ', $policy['warnings'] ?? []), 'uncertain'), 'uncertain grants are reported by route ID');
}

// Token-only fallback: a nonstandard app layout must work without a bootable application.
$scan = $tmp.'/model-scan';
foreach ([
    'app/Models/Root.php' => 'Root',
    'app/Domain/Orders/Archive/Models/History/Entry.php' => 'Entry',
    'app/Domain/Models/Sub/Models/Inner.php' => 'Inner',
    'app/Domain/NotModels/Unrelated.php' => 'Unrelated',
    'app/vendor/Package/Models/Library.php' => 'Library',
    'app/Models/vendor/Library.php' => 'OtherLibrary',
    'Modules/News/app/Models/Story.php' => 'Story',
    'Modules/News/Models/Note.php' => 'Note',
    'Modules/News/Entities/Article.php' => 'Article',
    'Modules/vendor/Models/Ignored.php' => 'Ignored',
    'outside/Models/Secret.php' => 'Outside',
] as $file => $class) {
    @mkdir(dirname($scan.'/'.$file), 0777, true);
    file_put_contents($scan.'/'.$file, "<?php\nnamespace Example;\nclass $class extends Base {}\n");
}
@symlink($scan.'/outside/Models', $scan.'/app/Domain/Models/Linked');
@symlink($scan.'/outside/Models/Secret.php', $scan.'/app/Models/Alias.php');
@symlink($scan.'/outside', $scan.'/Modules/Alias');
$found = \Cognate\Audit\Facts\ModelScanner::scan($scan);
$check(array_column($found, 'class') === [
    'Example\\Article', 'Example\\Entry', 'Example\\Inner', 'Example\\Note', 'Example\\Root', 'Example\\Story',
], 'model scan: nested Models and module layouts, excluding vendor and links');
$check(($found[1]['file'] ?? null) === 'app/Domain/Orders/Archive/Models/History/Entry.php'
    && $found[1]['line'] === 3 && ! $found[1]['abstract'], 'model scan: preserve the declaration site');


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
$router = new class
{
    public function getMiddlewareGroups(): array
    {
        return ['api' => ['throttle:api', static fn () => null], 'empty' => []];
    }

    public function getMiddleware(): array
    {
        return [];
    }
};
$expected = '{"global":["Acme\\\\First","Closure"],"groups":{"api":["throttle:api","Closure"],"empty":[]},"aliases":{}}';
$check(json_encode(RouteMiddleware::http(new class
{
    public function getGlobalMiddleware(): array
    {
        return [3 => 'Acme\\First', 7 => static fn () => null];
    }
}, $router)) === $expected, 'middleware: the global list, the groups and the aliases, with no alias still an object');
$check(json_encode(RouteMiddleware::http(new class
{
    protected $middleware = ['Acme\\First', 'Closure'];
}, $router)) === $expected, "middleware: Laravel 10's kernel has no getter for its global list");

// 1b3. http-middleware.php in an app that doesn't boot: one line that says why, no facts, and
// never Laravel's own fatal error. What it prints is read only when it finished.
$broken = $tmp.'/broken';
mkdir($broken.'/vendor', 0777, true);
mkdir($broken.'/bootstrap');
file_put_contents($broken.'/vendor/autoload.php', '<?php');
$boot = static function (string $app) use ($broken, $root): array {
    file_put_contents($broken.'/bootstrap/app.php', $app);
    $process = proc_open([PHP_BINARY, '-d', 'display_errors=stderr', $root.'/php/src/Audit/Facts/http-middleware.php'], [0 => ['file', '/dev/null', 'r'], 1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes, $broken);
    $stdout = (string) stream_get_contents($pipes[1]);
    $stderr = (string) stream_get_contents($pipes[2]);

    return [proc_close($process), $stdout, $stderr];
};
[$exit, $stdout, $stderr] = $boot("<?php\nnew Acme\\Gone();");
$check($exit === 1 && $stdout === '' && str_starts_with($stderr, 'the app did not boot as for a web request: Error: Class "Acme\\Gone" not found (') && substr_count($stderr, "\n") === 1, 'http middleware: an app that throws while it boots is one line and exit code 1 (got '.$exit.': '.trim($stderr).')');
[$exit, $stdout, $stderr] = $boot("<?php\nfunction twice() {}\nfunction twice() {}");
$check($exit !== 0 && $stdout === '' && str_contains($stderr, 'Cannot redeclare') && FactsCommand::httpMiddleware($exit, $stdout) === null, 'http middleware: a fatal error while the app boots gives no facts');
$printed = '{"global":["Acme\\\\First"],"groups":{},"aliases":{},"settings":{"guests":"default"}}';
$check(json_encode(FactsCommand::httpMiddleware(0, "a line of the app's\n".$printed)) === $printed, 'http middleware: what the script prints is read');
$check(FactsCommand::httpMiddleware(255, $printed) === null && FactsCommand::httpMiddleware(0, '') === null && FactsCommand::httpMiddleware(0, substr($printed, 0, -1)) === null && FactsCommand::httpMiddleware(0, '{"global":[],"groups":{},"aliases":{}}') === null, 'http middleware: an exit code, an empty, a cut or another output is no facts');

// 1b4. MiddlewareSettings: what the middleware classes and the configuration hold. A property that
// isn't there leaves its setting out, so nothing reads as Laravel's default by mistake.
$check(MiddlewareSettings::property(get_class(new class
{
    protected static $kept = ['a'];
}), 'kept') === ['a'], 'middleware settings: a protected static property is read');
$check(MiddlewareSettings::property(MiddlewareSettings::class, 'gone') === MiddlewareSettings::UNKNOWN && MiddlewareSettings::property('Acme\\Gone', 'kept') === MiddlewareSettings::UNKNOWN, 'middleware settings: a property or a class that is not there is unknown');
$check(MiddlewareSettings::known(['at' => null, 'headers' => MiddlewareSettings::UNKNOWN]) === ['at' => null], 'middleware settings: an unknown value is left out, a null one is not');
$check(MiddlewareSettings::redirect(null) === 'default' && MiddlewareSettings::redirect(static fn () => '/enter') === 'app' && MiddlewareSettings::redirect('trim') === 'app', "middleware settings: a redirect is Laravel's until the app gives one");

// Laravel before 12.48 has no HandleCors::skipWhen(), and php-facts of it must not read as unknown.
// Each class has the static state of laravel/framework 12.4.1, the oldest 12.x that is supported.
require __DIR__.'/laravel-12.4.php';
$config = new class
{
    public function get(string $key): mixed
    {
        return $key === 'session.cookie' ? 'app-session' : null;
    }
};
$old = MiddlewareSettings::read($config);
$check($old === [
    'cors' => ['config' => null, 'skip' => 0],
    'proxies' => ['at' => null, 'headers' => null, 'config' => null],
    'trim' => ['except' => [], 'skip' => 0],
    'empty_to_null' => ['skip' => 0],
    'cookies' => ['clear' => [], 'serialize' => false, 'session' => 'app-session'],
    'signature' => ['except' => []],
    'down' => ['except' => []],
    'guests' => 'default',
    'users' => 'default',
], 'middleware settings: a Laravel without a setting behaves as without it');
Illuminate\Foundation\Http\Middleware\PreventRequestsDuringMaintenance::except('/up');
$check(MiddlewareSettings::read($config)['down'] === ['except' => ['/up']], 'middleware settings: the health route stays open during artisan down');
$check(MiddlewareSettings::openWhenDown(get_class(new class extends Illuminate\Foundation\Http\Middleware\PreventRequestsDuringMaintenance
{
    protected $except = ['hooks/*'];
})) === ['hooks/*', '/up'], 'middleware settings: the paths the class names stay open too');
$check(MiddlewareSettings::openWhenDown('Acme\\Gone') === MiddlewareSettings::UNKNOWN, 'middleware settings: a class that is not there opens nothing');
$old = array_replace($old, ['down' => ['except' => ['/up']]]);
require __DIR__.'/livewire-callbacks.php';
$livewire = new Livewire\Mechanisms\HandleRequests\HandleRequests;
$livewire->skipRequestPayloadTamperingMiddleware();
$check(MiddlewareSettings::read($config) === $old, "middleware settings: Livewire's callback for its own requests is not the app's");
$livewire->skipAnother();
$check(MiddlewareSettings::read($config) === array_replace($old, ['trim' => ['except' => [], 'skip' => 1]]), 'middleware settings: another callback of Livewire\'s class counts');
Illuminate\Foundation\Http\Middleware\ConvertEmptyStringsToNull::skipWhen(static fn () => true);
$check(MiddlewareSettings::read($config)['empty_to_null'] === ['skip' => 1], 'middleware settings: a callback of the app counts');
$check(MiddlewareSettings::property(get_class(new class
{
    public static function skipWhen(): void {}
}), 'skipCallbacks', 'skipWhen', []) === MiddlewareSettings::UNKNOWN && MiddlewareSettings::property('Acme\\Gone', 'kept', 'keep', []) === MiddlewareSettings::UNKNOWN, 'middleware settings: a setting that is there and kept elsewhere is unknown');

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

// 1d. The tenant schema: where an app keeps its tenant migrations, and which of the two
//     model:show results (central or tenant database) a model's entry keeps.
if (! class_exists(TenantSchema::class)) {
    $check(false, 'tenant schema: Cognate\\Audit\\Facts\\TenantSchema exists');
} else {
    $layout = $tmp.'/tenant-layout';
    foreach ([
        'database/migrations/2026_01_01_000000_central.php',
        'database/central/2026_01_01_000001_central.php',
        'database/tenant/2026_01_01_000002_a.php',
        'database/tenant/notes.txt',
        'database/migrations/tenant/2026_01_01_000001_b.php',
        'Modules/Shop/database/migrations/tenant/2026_01_01_000003_c.php',
        'database/elsewhere/2026_01_01_000004_d.php',
    ] as $path) {
        @mkdir(dirname($layout.'/'.$path), 0777, true);
        file_put_contents($layout.'/'.$path, '<?php');
    }
    $found = TenantSchema::directories($layout, []);
    $check($found === ['from' => 'directories', 'directories' => ['Modules/Shop/database/migrations/tenant', 'database/migrations/tenant', 'database/tenant']], 'tenant schema: the conventional tenant directories; central ones and database/migrations itself are left out');
    $check(TenantSchema::files($layout, $found['directories']) === ['database/migrations/tenant/2026_01_01_000001_b.php', 'database/tenant/2026_01_01_000002_a.php', 'Modules/Shop/database/migrations/tenant/2026_01_01_000003_c.php'], 'tenant schema: the migration files in the order the migrator runs them (by name, across directories)');
    $check(TenantSchema::directories($layout, [$layout.'/database/elsewhere', $layout.'/database/missing']) === ['from' => 'tenancy_config', 'directories' => ['database/elsewhere']], 'tenant schema: the tenancy config\'s --path replaces the conventional directories; a path that doesn\'t exist is dropped');
    $check(TenantSchema::directories($layout, [$layout.'/database/missing']) === $found, 'tenant schema: when no configured path exists, the conventional directories are used');
    $check(TenantSchema::directories($source, []) === ['from' => 'directories', 'directories' => []], 'tenant schema: an app without tenant migrations has no tenant directories');

    $shown = static function (array $columns, array $virtual = []): stdClass {
        $attributes = [];
        foreach ($columns as $name) {
            $attributes[] = (object) ['name' => $name, 'type' => 'varchar', 'cast' => null];
        }
        foreach ($virtual as $name) {
            $attributes[] = (object) ['name' => $name, 'type' => null, 'cast' => 'accessor'];
        }

        return (object) ['table' => 'things', 'attributes' => $attributes];
    };
    $narrow = $shown(['id', 'name']);
    $wide = $shown(['id', 'name', 'motif', 'inked_at']);
    $rows = [
        'unknown side, the tenant table wider: tenant, with a conflict' => [[null, $narrow, $wide], ['tenant', 'columns', true]],
        'unknown side, the table only in the tenant database: tenant' => [[null, $shown([]), $wide], ['tenant', 'columns', false]],
        'unknown side, the table only in the central database: central' => [[null, $narrow, $shown([])], ['central', 'columns', false]],
        'unknown side, as many columns but other ones: central (a tie), with a conflict' => [[null, $shown(['id', 'name', 'hue']), $shown(['id', 'name', 'tint'])], ['central', 'columns', true]],
        'unknown side, the same columns: central, no conflict' => [[null, $narrow, $shown(['name', 'id'])], ['central', 'columns', false]],
        'virtual attributes (accessors) are not columns' => [[null, $shown(['id', 'name'], ['a', 'b', 'c']), $shown(['id', 'name', 'motif'])], ['tenant', 'columns', true]],
        'central by its connection, although the tenant table is wider' => [[['central', 'connection'], $narrow, $wide], ['central', 'connection', true]],
        'central by the tenancy config, although the tenant table is wider' => [[['central', 'tenancy_config'], $narrow, $wide], ['central', 'tenancy_config', true]],
        'tenant by its connection, although the central table is wider' => [[['tenant', 'connection'], $wide, $narrow], ['tenant', 'connection', true]],
        'shown only by the central pass' => [[null, $narrow, null], ['central', 'shown', false]],
        'known tenant, but shown only by the central pass' => [[['tenant', 'connection'], $narrow, null], ['central', 'shown', false]],
        'shown by neither pass' => [[null, null, null], [null, null, false]],
    ];
    foreach ($rows as $what => [[$side, $central, $tenant], $expected]) {
        $picked = TenantSchema::pick($side[0] ?? null, $side[1] ?? null, $central, $tenant);
        $got = [$picked['schema'], $picked['by'], $picked['conflict'] !== null];
        $check($got === $expected, 'tenant schema: '.$what.($got === $expected ? '' : ' (got '.json_encode($got).')'));
    }

    $tenancy = [
        'central_connection' => 'central',
        'central_models' => ['App\\Models\\Totem'],
        'connections' => [
            'App\\Models\\Totem' => null,
            'App\\Models\\Sigil' => 'central',
            'App\\Models\\Glyph' => null,
            'App\\Models\\Quill' => 'tenant',
            'App\\Models\\Cairn' => 'elsewhere',
        ],
    ];
    $check(TenantSchema::side('App\\Models\\Totem', $tenancy) === ['central', 'tenancy_config'], 'tenant schema: the tenancy config\'s tenant (or domain) model is central');
    $check(TenantSchema::side('App\\Models\\Sigil', $tenancy) === ['central', 'connection'], 'tenant schema: a model on the central connection (an explicit $connection or a trait) is central');
    $check(TenantSchema::side('App\\Models\\Quill', $tenancy) === ['tenant', 'connection'], 'tenant schema: a model on the tenant connection is tenant');
    $check(TenantSchema::side('App\\Models\\Glyph', $tenancy) === [null, null] && TenantSchema::side('App\\Models\\Cairn', $tenancy) === [null, null], 'tenant schema: the default connection, or another one, leaves the side to the columns');
    $check(TenantSchema::side('App\\Models\\Sigil', null) === [null, null], 'tenant schema: without the tenancy facts no side is known');
}

// 1e. Fail closed: when the facts can't be used (FactsCommand::unusable).
if (! method_exists(FactsCommand::class, 'unusable')) {
    $check(false, 'fail closed: FactsCommand::unusable exists');
} else {
    $ok = ['status' => 'ok'];
    $skipped = ['status' => 'skipped'];
    $failed = ['status' => 'failed'];
    $stages = static fn (array $setup, array $migrate, array $routes, array $show): array => [
        'setup' => $setup,
        'phpstan' => ['status' => 'ok'],
        'migrate' => $migrate,
        'route:list' => $routes,
        'model:show' => $show,
        'lazy_loading' => ['status' => 'skipped'],
    ];
    $shownNone = ['status' => 'failed', 'models' => 3, 'ok' => 0];
    $cases = [
        'every stage ran and showed the models: usable' => [$stages($ok, $ok, $ok, ['status' => 'ok', 'models' => 4, 'ok' => 4]), false],
        'an app without models: usable' => [$stages($ok, $ok, $ok, ['status' => 'ok', 'models' => 0, 'ok' => 0]), false],
        'model:show showed one model of two, the other artisan stages failed: usable' => [$stages($ok, $failed, $failed, ['status' => 'partial', 'models' => 2, 'ok' => 1]), false],
        'model:show showed none of the models: unusable' => [$stages($ok, $ok, $ok, $shownNone), true],
        'every artisan stage that ran failed (migrate skipped): unusable' => [$stages($ok, $skipped, $failed, $shownNone), true],
        'every artisan stage that ran failed (model:show skipped): unusable' => [$stages($ok, $failed, $failed, $skipped), true],
        'every artisan stage skipped (a PHPStan-only run): usable' => [$stages($ok, $skipped, $skipped, $skipped), false],
        'setup failed, nothing ran: unusable' => [$stages($failed, $skipped, $skipped, $skipped), true],
    ];
    foreach ($cases as $what => [$given, $unusable]) {
        $reason = FactsCommand::unusable($given);
        $check(($reason !== null) === $unusable && $reason !== '', 'fail closed: '.$what.($reason !== null ? ' ('.$reason.')' : ''));
    }
}

// 1g. The hashes of the app's files (Sources): the same for the same source, wherever it is.
if (! class_exists(Cognate\Audit\Facts\Sources::class)) {
    $check(false, 'sources: the hashes of the app\'s files exist');
} else {
    $apps = [];
    foreach (['one' => "\n", 'two' => "\r\n"] as $name => $end) {
        $app = $apps[] = $tmp.'/sources-'.$name;
        foreach (['composer.lock' => '{}', '.env' => 'SECRET=x', 'config/app.php' => 'a', 'config/cognate-bridge.php' => $name, 'app/Models/Note.php' => 'b', 'app/Models/Tag.php' => 'c', 'app/Services/Rates.php' => 'd', 'app/notes.txt' => 'e', 'bootstrap/app.php' => 'f', 'bootstrap/cache/services.php' => $name, 'tests/T.php' => 'g', 'database/seeders/DatabaseSeeder.php' => 'h'] as $path => $text) {
            is_dir(dirname($app.'/'.$path)) || mkdir(dirname($app.'/'.$path), 0777, true);
            file_put_contents($app.'/'.$path, $text.$end.$text.$end);
        }
    }
    $of = static fn (string $app): array => Cognate\Audit\Facts\Sources::of($app, ['app/Models/Note.php', 'config/app.php', 'config/cognate-bridge.php', '.env', 'bootstrap/app.php', 'gone.php'], ['app', 'database/seeders']);
    $sources = $of($apps[0]);
    $check(array_keys($sources['read']) === ['app/Models/Note.php', 'bootstrap/app.php', 'composer.lock', 'config/app.php'], 'sources: the files the facts were taken from, no .env, no cache and not our own config (got '.json_encode(array_keys($sources['read'])).')');
    $check(array_keys($sources['other']) === ['app/Models/Tag.php', 'app/Services/Rates.php'], 'sources: the rest of the app\'s PHP files (got '.json_encode(array_keys($sources['other'])).')');
    $check($sources['roots'] === ['app'], 'sources: database/ is no directory where a new file counts, though Composer loads it (got '.json_encode($sources['roots']).')');
    $check($sources === $of($apps[1]), 'sources: another directory and CRLF line ends give the same hashes');
    $check($sources['read']['config/app.php'] === hash('sha256', "a\na\n"), 'sources: SHA-256 of the file with LF line ends');
}

// 1f. route:list entries get the router's facts for the same route (FactsCommand::mergeRouter),
// whichever form route:list prints a `{x:col}` binding field in: Laravel 13 prints it inside a
// required parameter, Laravel 12 leaves it out, and neither prints it inside an optional one.
if (! method_exists(FactsCommand::class, 'mergeRouter')) {
    $check(false, 'router facts: FactsCommand::mergeRouter exists');
} else {
    $routerRoutes = static fn (): array => [
        (object) ['order' => 0, 'domain' => null, 'methods' => ['GET', 'HEAD'], 'uri' => 'posts/{post}', 'listed_uri' => 'posts/{post}', 'wheres' => (object) [], 'bindings' => [['field' => 'id']]],
        (object) ['order' => 1, 'domain' => null, 'methods' => ['GET', 'HEAD'], 'uri' => 'bound/posts/{post}', 'listed_uri' => 'bound/posts/{post:slug}', 'wheres' => (object) [], 'bindings' => [['field' => 'slug']]],
        (object) ['order' => 2, 'domain' => null, 'methods' => ['GET', 'HEAD'], 'uri' => 'drafts/{post?}', 'listed_uri' => 'drafts/{post?}', 'wheres' => (object) [], 'bindings' => [['field' => 'slug']]],
        (object) ['order' => 3, 'domain' => null, 'methods' => ['GET', 'HEAD'], 'uri' => 'notes/{note}', 'wheres' => (object) []],
    ];
    $listed = static fn (array $uris): array => array_map(static fn (string $uri): object => (object) ['domain' => null, 'method' => 'GET|HEAD', 'uri' => $uri], $uris);
    $orders = static fn (array $routes): array => array_map(static fn (object $r): array => [$r->order ?? null, $r->bindings[0]['field'] ?? null], $routes);
    // Laravel 13: the field in the required parameter, none in the optional one.
    $l13 = $listed(['bound/posts/{post:slug}', 'drafts/{post?}', 'notes/{note}', 'posts/{post}']);
    $check(FactsCommand::mergeRouter($l13, $routerRoutes()) === 4 && $orders($l13) === [[1, 'slug'], [2, 'slug'], [3, null], [0, 'id']], 'router facts: route:list printing `{x:col}` (Laravel 13) matches every route, each to its own (got '.json_encode($orders($l13)).')');
    // Laravel 12: no field anywhere. `bound/posts/{post}` has no plain twin, so it is the field route.
    $l12 = $listed(['bound/posts/{post}', 'drafts/{post?}', 'notes/{note}', 'posts/{post}']);
    $check(FactsCommand::mergeRouter($l12, $routerRoutes()) === 4 && $orders($l12) === [[1, 'slug'], [2, 'slug'], [3, null], [0, 'id']], 'router facts: route:list without the fields (Laravel 12) matches every route by its bare URI (got '.json_encode($orders($l12)).')');
}

// 2. Golden test on the fixture app
$work = getenv('COGNATE_TEST_WORK_DIR') ?: rtrim(sys_get_temp_dir(), '/').'/cognate-facts-test-'.PHP_MAJOR_VERSION.PHP_MINOR_VERSION;
$out = $work.'-out/php-facts.json';
$bin = $root.'/php/bin/cognate-facts';

$run = static function (array $args, array $env = []): int {
    $process = proc_open([PHP_BINARY, ...$args], [0 => ['file', '/dev/null', 'r'], 1 => STDOUT, 2 => STDERR], $pipes, null, $env === [] ? null : [...getenv(), ...$env]);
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
    // The only errors are the expected warnings: the tenant migration with PostgreSQL-only SQL, and
    // the five tables both schemas create with other columns.
    $reported = array_map(static fn (array $e): string => $e['severity'].' '.$e['stage'].' '.($e['subject'] ?? ''), $facts['errors']);
    sort($reported);
    $expectedErrors = [
        'warning migrate database/tenant/2026_01_01_000004_add_tag_label_check.php',
        'warning model:show App\\Models\\Glyph',
        'warning model:show App\\Models\\Lantern',
        'warning model:show App\\Models\\Rune',
        'warning model:show App\\Models\\Sigil',
        'warning model:show App\\Models\\Totem',
    ];
    $check($reported === $expectedErrors, 'golden: the only errors are the expected warnings'.($reported === $expectedErrors ? '' : ' (got '.json_encode($reported).')'));
    $failedMigration = array_values(array_filter($facts['errors'], static fn (array $e): bool => $e['stage'] === 'migrate'))[0] ?? [];
    $check(str_contains($failedMigration['message'] ?? '', '2026_01_01_000004_add_tag_label_check.php') && str_contains($failedMigration['detail'] ?? '', 'CONSTRAINT'), 'golden: the failed tenant migration is named in the message, its database error is in detail');
    $tenantStage = $facts['stages']['migrate']['tenant'] ?? [];
    $check(array_intersect_key($tenantStage, array_flip(['from', 'paths', 'migrations', 'migrated', 'failed'])) == ['from' => 'tenancy_config', 'paths' => ['database/tenant'], 'migrations' => 3, 'migrated' => 2, 'failed' => 1], 'golden: the tenant migrations come from the tenancy config and run one file at a time (3, 1 failed)');
    $read = array_keys($facts['sources']['read'] ?? []);
    $wanted = ['app/Models/Glyph.php', 'app/Providers/AppServiceProvider.php', 'bootstrap/app.php', 'composer.json', 'composer.lock', 'config/tenancy.php', 'database/tenant/2026_01_01_000003_create_tags_table.php', 'routes/web.php'];
    $check(array_diff($wanted, $read) === [], 'golden: the facts have the hashes of the files they were taken from (missing '.json_encode(array_values(array_diff($wanted, $read))).')');
    $check(array_filter([...$read, ...array_keys($facts['sources']['other'] ?? [])], static fn (string $p): bool => preg_match('#(^|/)\.env|^vendor/|^storage/|^/#', $p) === 1) === [], 'golden: no .env, vendor/ or storage/ file is among them');
    $check(($facts['stages']['model:show']['tenant']['conflicts'] ?? null) === 5, 'golden: the five tables both schemas create with other columns are counted');

    $models = [];
    foreach ($facts['laravel']['models'] as $model) {
        $models[$model['class']] = $model;
    }
    $columns = static function (?array $model): array {
        $out = [];
        foreach ($model['raw']['attributes'] ?? [] as $attribute) {
            if ($attribute['type'] !== null) {
                $out[$attribute['name']] = $attribute['cast'];
            }
        }

        return $out;
    };
    $placed = static fn (string $class): array => [$models[$class]['schema'] ?? null, $models[$class]['schema_by'] ?? null, array_keys($columns($models[$class] ?? null))];
    $tag = $columns($models['App\\Models\\Tag'] ?? null);
    $check(array_slice($placed('App\\Models\\Tag'), 0, 2) === ['tenant', 'columns'] && ($tag['swatch'] ?? null) === 'array' && ($tag['uses'] ?? null) === 'integer' && array_key_exists('label', $tag), 'golden: a table only the tenant migrations create gets its columns and casts from the tenant database (Tag)');
    $glyph = $columns($models['App\\Models\\Glyph'] ?? null);
    $check(array_slice($placed('App\\Models\\Glyph'), 0, 2) === ['tenant', 'columns'] && ($glyph['inked_at'] ?? null) === 'datetime', 'golden: side unknown, the wider tenant table wins and its datetime cast is confirmed; it comes after the failed tenant migration (Glyph)');
    $check($placed('App\\Models\\Sigil') === ['central', 'connection', ['id', 'name']], 'golden: a model on the central connection through a trait keeps its central columns against a wider tenant table (Sigil)');
    $check($placed('App\\Models\\Rune') === ['central', 'connection', ['id', 'name']], 'golden: a model naming the central connection keeps its central columns against a wider tenant table (Rune)');
    $check($placed('App\\Models\\Totem') === ['central', 'tenancy_config', ['id', 'name']], 'golden: the tenancy config\'s tenant model keeps its central columns against a wider tenant table (Totem)');
    $check($placed('App\\Models\\Lantern') === ['central', 'columns', ['id', 'name', 'hue']], 'golden: side unknown, as many columns on both sides: central (Lantern)');
    $check(array_slice($placed('App\\Models\\Post'), 0, 2) === ['central', 'columns'] && in_array('meta', $placed('App\\Models\\Post')[2], true), 'golden: a table only the central migrations create stays central (Post)');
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
    $http = $facts['laravel']['http_middleware'] ?? [];
    $check(in_array('Illuminate\\Foundation\\Http\\Middleware\\TrimStrings', $http['global'] ?? [], true) && ($http['aliases']['auth'] ?? null) === 'Illuminate\\Auth\\Middleware\\Authenticate', "golden: the booted app's global middleware and aliases");
    $check(($http['groups']['api'] ?? null) === ['throttle:api', 'Illuminate\\Routing\\Middleware\\SubstituteBindings', 'Illuminate\\Http\\Middleware\\SetCacheHeaders'] && isset($http['aliases']['fixture.cache']), "golden: a group's members as bootstrap/app.php and then a service provider set them");
    $check(($facts['laravel']['mass_assignment'] ?? null) === ['unguarded' => false, 'prevents_silent_discards' => false, 'snake_attributes' => true], "golden: the booted app's mass assignment switches");

    // Route model binding, read from the router: a `{x:col}` field (route:list prints it in a
    // required parameter only), a route key from the model or a trait, scoped bindings, and the
    // parameters a router binder resolves, which implicit binding leaves alone.
    $byUri = [];
    $described = 0;
    foreach ($facts['laravel']['routes'] as $route) {
        $byUri[$route['uri']] = $route;
        if (is_array($route['explicit_bindings'] ?? null) && is_array($route['bindings'] ?? null)) {
            $described++;
        }
    }
    $binding = static fn (string $uri, int $i = 0): array => $byUri[$uri]['bindings'][$i] ?? [];
    $pick = static fn (array $b, array $keys): array => array_intersect_key($b, array_flip($keys));
    $check($described === count($facts['laravel']['routes']), 'golden: every route carries explicit_bindings and bindings');
    $routeField = ['parameter' => 'post', 'field_from' => 'route', 'field' => 'slug', 'scoped' => false];
    $check($pick($binding('bound/posts/{post:slug}'), array_keys($routeField)) == $routeField && isset($byUri['bound/posts/{post:slug}']['order']), 'golden: a `{post:slug}` route binds by the field it names, and keeps its router order');
    $check($pick($binding('bound/drafts/{post?}'), array_keys($routeField)) == $routeField && isset($byUri['bound/drafts/{post?}']['order']), 'golden: an optional `{post:slug?}` route binds by its field too, though route:list prints it as `{post?}`');
    $check(($binding('bound/users/{user}/posts/{post:slug}', 0)['scoped'] ?? null) === false && $pick($binding('bound/users/{user}/posts/{post:slug}', 1), ['field', 'scoped']) == ['field' => 'slug', 'scoped' => true], 'golden: a field after a bound parameter scopes the binding to it');
    $check($pick($binding('bound/scoped/{user}/posts/{post}', 1), ['field_from', 'field', 'scoped']) == ['field_from' => 'model', 'field' => 'id', 'scoped' => true], 'golden: scopeBindings() scopes the binding without a field');
    $check($pick($binding('bound/lanterns/{lantern}'), ['field_from', 'field', 'route_key_by', 'route_key_at']) == ['field_from' => 'model', 'field' => 'code', 'route_key_by' => 'App\\Models\\Lantern', 'route_key_at' => 'app/Models/Lantern.php:14'], "golden: the model's getRouteKeyName() names the column, with where it is written");
    $check($pick($binding('bound/runes/{rune}'), ['field', 'route_key_by', 'route_key_at']) == ['field' => 'handle', 'route_key_by' => 'App\\Models\\Rune', 'route_key_at' => 'app/Models/Concerns/RoutesByHandle.php:10'], "golden: a trait's getRouteKeyName() is read where the trait writes it");
    $check(($byUri['bound/totems/{totem}']['explicit_bindings'] ?? null) === ['totem'] && ($byUri['bound/totems/{totem}']['bindings'] ?? null) === [] && ($byUri['bound/sigils/{sigil}']['explicit_bindings'] ?? null) === ['sigil'] && ($byUri['bound/sigils/{sigil}']['bindings'] ?? null) === [], 'golden: Route::bind() and Route::model() parameters are explicit bindings, not implicit ones');
    $plain = $binding('posts/{post}');
    $check($pick($plain, ['field_from', 'field', 'route_key_by', 'scoped']) == ['field_from' => 'model', 'field' => 'id', 'route_key_by' => 'Illuminate\\Database\\Eloquent\\Model', 'scoped' => false] && ! isset($plain['route_key_at']), "golden: a plain model parameter binds by the model's key");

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

    // 4. An app that doesn't boot: every artisan stage fails and model:show shows none of the
    //    models. cognate-facts still writes the file, marked incomplete, and exits 4.
    $brokenOut = $work.'-out/php-facts-boot-fails.json';
    fwrite(STDOUT, "-- an app that doesn't boot: cognate-facts fails closed (--in-place on the work copy)\n");
    $started = time();
    $exit = $run([$bin, $work.'/app', '--in-place', '--work-dir', $work.'-boot-fails', '--out', $brokenOut, '--skip', 'phpstan,lazy_loading', '--quiet'], ['COGNATE_FIXTURE_BOOT_FAILS' => '1']);
    clearstatcache(true, $brokenOut);
    $broken = is_file($brokenOut) && filemtime($brokenOut) >= $started ? json_decode((string) file_get_contents($brokenOut), true) : null;
    $check($exit === 4, 'fail closed: an app that doesn\'t boot makes cognate-facts exit 4 (exit '.$exit.')');
    $check(is_array($broken) && ($broken['status'] ?? null) === 'incomplete' && is_string($broken['status_reason'] ?? null) && $broken['status_reason'] !== '' && ($broken['laravel']['models'] ?? null) === [], 'fail closed: the file is still written, marked incomplete with the reason, and holds no models');
    $check(is_array($broken) && ($broken['stages']['model:show']['ok'] ?? null) === 0 && ($broken['stages']['model:show']['models'] ?? 0) > 0 && ($broken['stages']['route:list']['status'] ?? null) === 'failed', 'fail closed: the stages show why (route:list failed, model:show showed none of the models)');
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
    foreach ($facts->errors as $error) {
        // The failing command's own output: a database message with the work copy's paths.
        unset($error->detail);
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
