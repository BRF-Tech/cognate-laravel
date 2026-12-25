<?php

/*
 * Writes tenant-jobs.json (Laravel 13) and tenant-jobs-12.json (Laravel 12): what Laravel and stancl/tenancy 3 do with the tenant-app fixture's
 * queued job, sent in one tenant, in another and outside both, where some of the jobs fail: on the
 * `sync` queue, and on the `database` and `redis` queues with a worker after the requests. Then it
 * sends the job in a tenant while a transaction of the central database is open, and before the
 * commit of a transaction of the tenant or of the central database, and a `sync` one after it. Run it from a Laravel app's
 * directory (one with vendor/ and stancl/tenancy), with APP_ENV=production, APP_DEBUG=false and
 * APP_KEY set, on an empty PostgreSQL database and an empty Redis server that the DB_* and REDIS_*
 * settings name (REDIS_EXTENSION: the extension's file, where php.ini doesn't load it):
 *
 *   php crates/cognate-gen/tests/fixtures/tenant-jobs.php > crates/cognate-gen/tests/fixtures/tenant-jobs.json
 *
 * Every request is one over HTTP to PHP's own server, which starts the app anew for each, and every
 * worker is a process of its own: tenancy, the queue and the connections keep nothing from the case
 * before. `steps` says where each request ended and each job ran: the tenant in the job's payload,
 * the tenant that was started, and PostgreSQL's schema. `without_bootstrapper` is an app whose
 * config/tenancy.php doesn't list stancl's queue bootstrapper: a job says nothing of its tenant.
 *
 * The tests of the generated tenant-app (crates/cognate-go-gen/tests/tenant-tests/bootstrap and
 * crates/cognate-gen/tests/app-tests/src/tenant_jobs.rs) read the cases, over the rows of
 * tenant-jobs-rows.json.
 */

namespace {
    require (getenv('RECORD_ROOT') ?: getcwd()).'/vendor/autoload.php';
}

namespace App\Models {
    /** The fixture's Tenant with the database a real app's has. */
    class Tenant extends \Stancl\Tenancy\Database\Models\Tenant implements \Stancl\Tenancy\Contracts\TenantWithDatabase
    {
        use \Stancl\Tenancy\Database\Concerns\HasDatabase;
    }
}

namespace {
    use App\Jobs\MarkNoteSeen;
    use App\Models\Tenant;
    use Illuminate\Foundation\Http\Events\RequestHandled;
    use Illuminate\Http\Request;
    use Illuminate\Queue\Events\JobProcessing;
    use Illuminate\Support\Facades\DB;
    use Illuminate\Support\Facades\Event;
    use Illuminate\Support\Facades\Redis;
    use Illuminate\Support\Facades\Route;

    foreach (['Models/Note', 'Models/KeyIndex', 'Models/AccessKey', 'Jobs/MarkNoteSeen', 'Http/Middleware/TenantFromAccessKey', 'Http/Controllers/NoteController'] as $file) {
        require __DIR__."/tenant-app/app/app/$file.php";
    }

    $root = getenv('RECORD_ROOT') ?: getcwd();
    $app = require $root.'/bootstrap/app.php';
    // The package's provider reads its configuration as it registers.
    $app->afterBootstrapping(Illuminate\Foundation\Bootstrap\LoadConfiguration::class, function () {
        $queue = require __DIR__.'/tenant-app/app/config/queue.php';
        if ($queue['connections']['database']['connection'] === null) {
            // PHP looks for the jobs table on the current connection: a tenant's has another schema.
            $queue['connections']['database']['table'] = 'public.jobs';
        }
        $tenancy = require __DIR__.'/tenant-app/app/config/tenancy.php';
        if (getenv('RECORD_WITHOUT_BOOTSTRAPPER')) {
            $tenancy['bootstrappers'] = array_values(array_diff($tenancy['bootstrappers'], [Stancl\Tenancy\Bootstrappers\QueueTenancyBootstrapper::class]));
        }
        config([
            'database.default' => 'pgsql',
            'queue' => $queue + ['failed' => ['driver' => 'database-uuids', 'database' => 'pgsql', 'table' => 'failed_jobs']],
            'cache.default' => 'array',
            'logging.default' => 'null',
            'tenancy' => [
                'database' => [
                    'central_connection' => 'pgsql',
                    'template_tenant_connection' => null,
                    'prefix' => 'tenant_',
                    'suffix' => '',
                    'managers' => ['pgsql' => Stancl\Tenancy\TenantDatabaseManagers\PostgreSQLSchemaManager::class],
                ],
                'features' => [],
            ] + $tenancy,
        ]);
    });
    $setup = json_decode(file_get_contents(__DIR__.'/tenant-jobs-rows.json'), true, flags: JSON_THROW_ON_ERROR);
    $seen = fn (string $queue) => [
        'notes' => DB::connection('pgsql')->scalar($setup['notes']),
        'jobs' => $queue === 'redis' ? (string) Redis::connection()->llen('queues:notes') : DB::connection('pgsql')->scalar($setup['jobs']),
        'failed' => DB::connection('pgsql')->scalar($setup['failed']),
    ];

    // What the server and the workers have beside the app itself.
    $serve = function () use ($app, $seen) {
        $app->booted(function () use ($seen) {
            Event::listen(Stancl\Tenancy\Events\TenancyInitialized::class, Stancl\Tenancy\Listeners\BootstrapTenancy::class);
            Event::listen(Stancl\Tenancy\Events\TenancyEnded::class, Stancl\Tenancy\Listeners\RevertToCentralContext::class);
            $step = function (array $what) {
                $at = DB::selectOne("SELECT current_schema() AS schema, current_setting('search_path') AS search_path");
                $what += ['tenant' => tenant()?->getTenantKey(), 'schema' => $at->schema, 'search_path' => $at->search_path];
                file_put_contents(getenv('RECORD_STEPS'), json_encode($what, JSON_THROW_ON_ERROR)."\n", FILE_APPEND);
            };
            Event::listen(RequestHandled::class, fn ($e) => $step(['request' => $e->request->path()]));
            Event::listen(JobProcessing::class, fn ($e) => $step([
                'job' => unserialize($e->job->payload()['data']['command'])->noteId,
                'payload_tenant' => $e->job->payload()['tenant_id'] ?? null,
            ]));

            Route::middleware('api')->prefix('api')->group(function () {
                Route::middleware(App\Http\Middleware\TenantFromAccessKey::class)->post('v1/notes/{id}/seen', [App\Http\Controllers\NoteController::class, 'seen']);
                Route::post('v1/central/notes/{id}/seen', [App\Http\Controllers\NoteController::class, 'seenCentral']);
            });
            $in = fn (Closure $do) => Tenant::query()->findOrFail('south')->run(function () use ($do) {
                $do();
            });
            Route::middleware('api')->post('tenant', function () use ($in) {
                $in(function () {
                    MarkNoteSeen::dispatch(1);
                });

                return [];
            });
            // On `database` the job waits for the commit (config/queue.php) of the transaction it was
            // sent in; on `sync` it runs at once, on the tenant's connection, which that transaction
            // isn't on. On `redis` it is pushed at once, and a rollback leaves it there.
            Route::middleware('api')->post('central/{end}', function (string $end) use ($in, $seen) {
                $inside = null;
                try {
                    DB::transaction(function () use ($end, $in, $seen, &$inside) {
                        $in(function () {
                            MarkNoteSeen::dispatch(1);
                        });
                        $inside = $seen(config('queue.default'));
                        if ($end === 'rollback') {
                            throw new RuntimeException($end);
                        }
                    });
                } catch (RuntimeException) {
                }

                return $inside;
            });
            // Sent before the commit (`beforeCommit()`): in a transaction of the tenant, of the central
            // database, and in a tenant around which the central one is open. `after`: sent to wait for
            // the commit (`afterCommit()`).
            Route::middleware('api')->post('{when}/{where}/{end}', function (string $when, string $where, string $end) use ($in, $seen) {
                $inside = null;
                $send = function () use ($when) {
                    $when === 'after' ? MarkNoteSeen::dispatch(1)->afterCommit() : MarkNoteSeen::dispatch(1)->beforeCommit();
                };
                $body = $where === 'around' ? fn () => $in($send) : $send;
                $ended = function () use ($when, $end, $body, $seen, &$inside) {
                    try {
                        DB::transaction(function () use ($when, $end, $body, $seen, &$inside) {
                            if ($end !== 'savepoint') {
                                $body();
                            }
                            if ($when === 'after') {
                                $inside = $seen(config('queue.default'));
                            }
                            if ($end === 'rollback') {
                                throw new RuntimeException($end);
                            }
                            if ($end === 'savepoint') {
                                try {
                                    DB::transaction(function () use ($end, $body) {
                                        $body();
                                        throw new RuntimeException($end);
                                    });
                                } catch (RuntimeException) {
                                }
                            }
                        });
                    } catch (RuntimeException) {
                    }
                };
                $where === 'tenant' ? $in($ended) : $ended();

                return ['inside' => $inside];
            })->whereIn('when', ['before', 'after']);
        });
    };

    if (PHP_SAPI === 'cli-server') {
        $serve();
        $kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);
        $response = $kernel->handle($request = Request::capture())->send();
        $kernel->terminate($request, $response);

        return;
    }
    if ($argc > 1) {
        $serve();
        exit($app->make(Illuminate\Contracts\Console\Kernel::class)->handle(
            new Symfony\Component\Console\Input\ArgvInput($argv),
            new Symfony\Component\Console\Output\StreamOutput(STDERR),
        ));
    }

    $app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
    // Without the package's provider every tenancy() is another one, and a job never names its tenant:
    // what an old bootstrap/cache/packages.php leaves (`php artisan package:discover` writes it).
    if (! $app->providerIsLoaded(Stancl\Tenancy\TenancyServiceProvider::class)) {
        throw new LogicException('stancl/tenancy is not registered.');
    }
    foreach ([...$setup['create'], ...$setup['php']] as $sql) {
        DB::statement($sql);
    }
    // Without the package's id_generator a tenant's key is an integer: 'north' reads as 0, and the queue
    // bootstrapper takes a job of the tenant 0 for one without a tenant.
    if (Tenant::query()->findOrFail('north')->getTenantKey() !== 'north') {
        throw new LogicException("The tenants' keys are not texts.");
    }
    $steps = tempnam(sys_get_temp_dir(), 'steps');
    $php = [PHP_BINARY, ...($file = getenv('REDIS_EXTENSION')) ? ['-d', 'extension='.$file] : []];
    $env = function (string $queue, ?string $on, array $more = []) use ($root, $steps) {
        $all = ['RECORD_ROOT' => $root, 'RECORD_STEPS' => $steps, 'QUEUE_CONNECTION' => $queue] + $more + getenv();
        unset($all['DB_QUEUE_CONNECTION']);

        return $on === null ? $all : $all + ['DB_QUEUE_CONNECTION' => $on];
    };
    $servers = [];
    register_shutdown_function(function () use (&$servers, $steps) {
        foreach ($servers as $server) {
            proc_terminate($server);
        }
        unlink($steps);
    });
    $server = function (array $env) use (&$servers, $php, $root): string {
        $at = '127.0.0.1:'.(18200 + count($servers));
        $servers[] = proc_open([...$php, '-S', $at, __FILE__], [['file', '/dev/null', 'r'], STDERR, ['file', '/dev/null', 'w']], $pipes, $root, $env);
        for ($i = 0; $i < 100; $i++) {
            if ($open = @stream_socket_client("tcp://$at", $code, $why, 1)) {
                fclose($open);

                return "http://$at";
            }
            usleep(50_000);
        }
        throw new RuntimeException('The server did not start.');
    };
    $post = function (string $url, array $headers = []): array {
        $to = fopen($url, 'r', false, stream_context_create(['http' => [
            'method' => 'POST', 'ignore_errors' => true, 'timeout' => 30,
            'header' => ['Accept: application/json', 'Content-Length: 0', ...$headers],
        ]]));
        $body = stream_get_contents($to);

        return [(int) explode(' ', stream_get_meta_data($to)['wrapper_data'][0])[1], $body];
    };
    $worker = function (array $env, string $how) use ($php, $root) {
        $run = proc_open([...$php, __FILE__, 'queue:work', $how, '--sleep=0'], [['file', '/dev/null', 'r'], STDERR, STDERR], $pipes, $root, $env);
        if ($code = proc_close($run)) {
            throw new RuntimeException("The worker ended with $code.");
        }
    };
    $reset = function () use ($setup, $steps) {
        foreach ($setup['reset'] as $sql) {
            DB::statement($sql);
        }
        Redis::connection()->flushdb();
        file_put_contents($steps, '');
    };
    $taken = fn () => array_map(fn ($line) => json_decode($line, true, flags: JSON_THROW_ON_ERROR), file($steps, FILE_IGNORE_NEW_LINES));
    $requests = function (string $url) use ($setup, $post): array {
        $statuses = [];
        foreach ($setup['requests'] as $send) {
            $statuses[] = $post($url.$send['path'], $send['tenant'] === null ? [] : ['X-Access-Key: '.$send['tenant']])[0];
        }

        return $statuses;
    };

    $cases = [];
    foreach (['sync', 'database', 'redis'] as $queue) {
        $with = $env($queue, 'pgsql');
        $url = $server($with);
        $reset();
        $case = ['queue' => $queue, 'statuses' => $requests($url), 'sent' => $seen($queue)];
        if ($queue !== 'sync') {
            // One worker for every tenant's jobs.
            $worker($with, '--stop-when-empty');
        }
        $case += ['done' => $seen($queue), 'steps' => $taken()];
        if ($queue !== 'sync') {
            // And a worker for each job.
            $reset();
            $requests($url);
            for ($i = 0; $i < 10 && $seen($queue)['jobs'] !== '0'; $i++) {
                $worker($with, '--once');
            }
            $case += ['done_by_a_worker_each' => $seen($queue), 'steps_of_a_worker_each' => $taken()];
        }
        $cases[] = $case;
    }

    // A Redis connection the configuration hasn't got: the app starts, and sending is the error.
    $reset();
    $undefined = ['statuses' => $requests($server($env('redis', 'pgsql', ['REDIS_QUEUE_CONNECTION' => 'nowhere']))), 'done' => $seen('redis')];

    $without = [];
    foreach (['sync', 'database', 'redis'] as $queue) {
        $with = $env($queue, 'pgsql', ['RECORD_WITHOUT_BOOTSTRAPPER' => '1']);
        $reset();
        [$status, $body] = $post($server($with).'/tenant');
        if ($status !== 200) {
            throw new RuntimeException("$queue without the bootstrapper: $status $body");
        }
        $case = ['queue' => $queue, 'sent' => $seen($queue)];
        if ($queue !== 'sync') {
            $worker($with, '--stop-when-empty');
        }
        $without[] = $case + ['done' => $seen($queue), 'steps' => $taken()];
    }

    $central = [];
    foreach (['sync', 'database', 'redis'] as $queue) {
        $with = $env($queue, 'pgsql');
        $url = $server($with);
        foreach (['commit', 'rollback'] as $end) {
            $reset();
            [$status, $inside] = $post("$url/central/$end");
            if ($status !== 200) {
                throw new RuntimeException("$queue $end: $status $inside");
            }
            $case = ['queue' => $queue, 'end' => $end, 'inside' => json_decode($inside, true), 'sent' => $seen($queue)];
            if ($queue !== 'sync') {
                $worker($with, '--stop-when-empty');
            }
            $central[] = $case + ['done' => $seen($queue), 'steps' => $taken()];
        }
    }

    // `on`: the connection of the jobs table; without one PHP uses the default connection at the time
    // the queue is made: before Laravel 13.30 stancl's bootstrapper makes it, while that is the
    // central one; since then the first job does.
    $before = [];
    foreach ([['database', 'pgsql'], ['database', null], ['redis', 'pgsql']] as [$queue, $on]) {
        $with = $env($queue, $on);
        $url = $server($with);
        foreach (['tenant', 'central', 'around'] as $where) {
            foreach (['commit', 'rollback', 'savepoint'] as $end) {
                $reset();
                [$status, $body] = $post("$url/before/$where/$end");
                if ($status !== 200) {
                    throw new RuntimeException("$queue $where $end: $status $body");
                }
                $case = ['queue' => $queue, 'on' => $on, 'transaction' => $where, 'end' => $end, 'sent' => $seen($queue)];
                $worker($with, '--stop-when-empty');
                $before[] = $case + ['done' => $seen($queue), 'steps' => $taken()];
            }
        }
    }

    // A `sync` job that waits for the commit: PHP makes its payload and runs it only then, when a tenant
    // inside the transaction has ended.
    $after = [];
    foreach ([true, false] as $bootstrapper) {
        $url = $server($env('sync', 'pgsql', $bootstrapper ? [] : ['RECORD_WITHOUT_BOOTSTRAPPER' => '1']));
        foreach (['tenant', 'around'] as $where) {
            foreach (['commit', 'rollback'] as $end) {
                $reset();
                [$status, $body] = $post("$url/after/$where/$end");
                if ($status !== 200) {
                    throw new RuntimeException("sync after $where $end: $status $body");
                }
                $after[] = [
                    'bootstrapper' => $bootstrapper, 'transaction' => $where, 'end' => $end,
                    'inside' => json_decode($body, true)['inside'], 'done' => $seen('sync'), 'steps' => $taken(),
                ];
            }
        }
    }

    echo json_encode([
        'requests' => $cases, 'undefined_redis' => $undefined, 'without_bootstrapper' => $without, 'central_transaction' => $central, 'before_commit' => $before,
        'sync_after_commit' => $after,
    ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
}
