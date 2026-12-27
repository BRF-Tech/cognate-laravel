<?php

/*
 * Writes tenant-errors.json: the tenant Laravel and stancl/tenancy 3 go on in after an error left
 * the callback of `$tenant->run()` or `tenancy()->central()`. Run it from a Laravel app's directory
 * (one with vendor/ and stancl/tenancy; nothing in it is changed, and the app itself isn't started),
 * with PHP's SQLite:
 *
 *   php crates/cognate-gen/tests/fixtures/tenant-errors.php > crates/cognate-gen/tests/fixtures/tenant-errors.json
 *
 * Every case is a request in tenant `one`, whose outer middleware also says where it is after the
 * response. `at` is the tenant and the name in the database the current connection reads: `central`,
 * `one` or `two`. crates/cognate-go-gen/tests/mysql.rs says which of these a generated app answers
 * and which are gaps.
 */

namespace {
    $loader = require getcwd().'/vendor/autoload.php';
    error_reporting(E_ALL & ~E_DEPRECATED);
}

namespace Recorder {
    use Illuminate\Contracts\Queue\ShouldQueue;
    use Illuminate\Foundation\Bus\Dispatchable;
    use Illuminate\Queue\InteractsWithQueue;
    use Illuminate\Support\Facades\DB;
    use Stancl\Tenancy\Contracts\TenantWithDatabase;
    use Stancl\Tenancy\Database\Concerns\HasDatabase;

    class Tenant extends \Stancl\Tenancy\Database\Models\Tenant implements TenantWithDatabase
    {
        use HasDatabase;
    }

    class Said
    {
        public static array $steps = [];

        public static function at(string $step): void
        {
            self::$steps[$step] = [tenant()?->getTenantKey(), DB::table('places')->value('name')];
        }
    }

    class Sent implements ShouldQueue
    {
        use Dispatchable, InteractsWithQueue;

        public function handle(): void
        {
            Said::at('job');
        }
    }

    class Failing implements ShouldQueue
    {
        use Dispatchable, InteractsWithQueue;

        public function handle(): void
        {
            tenancy()->central(fn () => throw new \RuntimeException('in the job'));
        }

        public function failed(): void
        {
            Said::at('failed');
        }
    }
}

namespace {
    use Illuminate\Contracts\Http\Kernel;
    use Illuminate\Foundation\Application;
    use Illuminate\Http\Request;
    use Illuminate\Support\Facades\DB;
    use Illuminate\Support\Facades\Route;
    use Recorder\Failing;
    use Recorder\Said;
    use Recorder\Sent;
    use Recorder\Tenant;

    $base = sys_get_temp_dir().'/tenant-errors-'.getmypid();
    foreach (['bootstrap/cache', 'config', 'database', 'storage/framework/views', 'storage/logs'] as $dir) {
        mkdir("$base/$dir", 0777, true);
    }
    foreach (['central' => 'central', 'tenantone' => 'one', 'tenanttwo' => 'two'] as $file => $name) {
        $db = new PDO("sqlite:$base/database/$file");
        $db->exec('create table places (name text)');
        $db->exec("insert into places values ('$name')");
        if ($file === 'central') {
            $db->exec('create table tenants (id text primary key, data text, created_at text, updated_at text)');
            $db->exec("insert into tenants (id) values ('one'), ('two')");
        }
    }

    $app = Application::configure($base)->withExceptions(fn ($e) => $e->dontReport(RuntimeException::class))->create();
    $app->afterBootstrapping(Illuminate\Foundation\Bootstrap\LoadConfiguration::class, function ($app) use ($base) {
        config([
            'app.key' => 'base64:'.base64_encode(str_repeat('k', 32)),
            'app.debug' => false,
            'database.default' => 'central',
            'database.connections.central' => ['driver' => 'sqlite', 'database' => "$base/database/central", 'prefix' => ''],
            'queue.default' => 'sync',
            'cache.default' => 'array',
            'session.driver' => 'array',
            'tenancy' => [
                'tenant_model' => Tenant::class,
                'bootstrappers' => [
                    Stancl\Tenancy\Bootstrappers\DatabaseTenancyBootstrapper::class,
                    Stancl\Tenancy\Bootstrappers\QueueTenancyBootstrapper::class,
                ],
                'database' => [
                    'central_connection' => 'central',
                    'template_tenant_connection' => null,
                    'prefix' => 'tenant',
                    'suffix' => '',
                    'managers' => ['sqlite' => Stancl\Tenancy\TenantDatabaseManagers\SQLiteDatabaseManager::class],
                ],
            ],
        ]);
    });
    $app->afterBootstrapping(Illuminate\Foundation\Bootstrap\RegisterProviders::class, function ($app) {
        $app->register(Stancl\Tenancy\TenancyServiceProvider::class);
    });
    $app->booted(function ($app) {
        $app['events']->listen(Stancl\Tenancy\Events\TenancyInitialized::class, Stancl\Tenancy\Listeners\BootstrapTenancy::class);
        $app['events']->listen(Stancl\Tenancy\Events\TenancyEnded::class, Stancl\Tenancy\Listeners\RevertToCentralContext::class);
    });

    $fail = fn () => throw new RuntimeException('in the callback');
    $central = fn () => tenancy()->central($fail);
    $run = fn () => Tenant::find('two')->run($fail);
    $caught = function (Closure $what) {
        try {
            $what();
        } catch (RuntimeException) {
            Said::at('catch');
        }
    };
    $cases = [
        'central() returns' => fn () => tenancy()->central(fn () => Said::at('inside')),
        'run() returns' => fn () => Tenant::find('two')->run(fn () => Said::at('inside')),
        'central() throws' => fn () => $caught($central),
        'run() throws' => fn () => $caught($run),
        'central() throws inside DB::transaction()' => fn () => $caught(fn () => DB::transaction($central)),
        'run() throws inside DB::transaction()' => fn () => $caught(fn () => DB::transaction($run)),
        'DB::transaction() throws inside central()' => fn () => $caught(fn () => tenancy()->central(fn () => DB::transaction($fail))),
        'DB::transaction() throws inside run()' => fn () => $caught(fn () => Tenant::find('two')->run(fn () => DB::transaction($fail))),
        'run() throws inside central()' => fn () => $caught(fn () => tenancy()->central($run)),
        'central() throws inside run()' => fn () => $caught(fn () => Tenant::find('two')->run($central)),
        'caught inside central()' => fn () => tenancy()->central(fn () => $caught($run)),
        'caught inside run()' => fn () => Tenant::find('two')->run(fn () => $caught($central)),
        'finally' => function () use ($central) {
            try {
                try {
                    $central();
                } finally {
                    Said::at('finally');
                }
            } catch (RuntimeException) {
            }
        },
        'rescue()' => fn () => rescue($run, fn () => Said::at('rescue'), false),
        'a job sent from the catch' => function () use ($run) {
            try {
                $run();
            } catch (RuntimeException) {
                Sent::dispatch();
            }
        },
        "a job's failed()" => function () {
            try {
                Failing::dispatch();
            } catch (RuntimeException) {
            }
        },
        'central() throws, not caught' => $central,
        'run() throws, not caught' => $run,
    ];

    $kernel = $app->make(Kernel::class);
    $kernel->bootstrap();
    Route::aliasMiddleware('in-one', function ($request, $next) {
        tenancy()->initialize('one');
        $response = $next($request);
        Said::at('middleware');

        return $response;
    });
    $answers = [];
    $n = 0;
    foreach ($cases as $name => $case) {
        $uri = '/case-'.$n++;
        Route::get($uri, function () use ($case) {
            $case();
            Said::at('after');

            return 'done';
        })->middleware('in-one');
        Said::$steps = [];
        $response = $kernel->handle(Request::create($uri));
        $answers[$name] = ['status' => $response->getStatusCode(), 'at' => Said::$steps];
        while (DB::transactionLevel() > 0) {
            DB::rollBack();
        }
        tenancy()->end();
    }

    echo json_encode([
        'laravel' => $app->version(),
        'stancl' => Composer\InstalledVersions::getPrettyVersion('stancl/tenancy'),
        'cases' => $answers,
    ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR), "\n";
}
