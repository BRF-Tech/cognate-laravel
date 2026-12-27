<?php

/*
 * Writes tenant-relations.json: what Laravel and stancl/tenancy 3 answer the tenant-app fixture's
 * `KeyOwnerController`, whose models are on the central connection, in a tenant and outside any. The
 * tenant has tables of the same names with other rows (tenant-relations-rows.json). Run it from a
 * Laravel app's directory (one with vendor/ and stancl/tenancy), with APP_DEBUG=false and APP_KEY
 * set, on an empty PostgreSQL database that the DB_* settings name:
 *
 *   php crates/cognate-gen/tests/fixtures/tenant-relations.php > crates/cognate-gen/tests/fixtures/tenant-relations.json
 *
 * The tests of the generated tenant-app (crates/cognate-go-gen/tests/tenant-tests/bootstrap and
 * crates/cognate-gen/tests/app-tests/src/tenant_relations.rs) read them.
 */

namespace {
    require getcwd().'/vendor/autoload.php';
}

namespace App\Models {
    /** The fixture's Tenant with the database a real app's has. */
    class Tenant extends \Stancl\Tenancy\Database\Models\Tenant implements \Stancl\Tenancy\Contracts\TenantWithDatabase
    {
        use \Stancl\Tenancy\Database\Concerns\HasDatabase;
    }
}

namespace {
    use App\Http\Controllers\KeyOwnerController;
    use App\Http\Middleware\TenantFromAccessKey;
    use Illuminate\Support\Facades\DB;
    use Illuminate\Support\Facades\Event;
    use Illuminate\Support\Facades\Route;

    foreach (['Models/KeyIndex', 'Models/AccessKey', 'Models/KeyOwner', 'Http/Middleware/TenantFromAccessKey', 'Http/Controllers/KeyOwnerController'] as $file) {
        require __DIR__."/tenant-app/app/app/$file.php";
    }

    $app = require getcwd().'/bootstrap/app.php';
    // The package's provider reads its configuration as it registers.
    $app->afterBootstrapping(Illuminate\Foundation\Bootstrap\LoadConfiguration::class, function () {
        config([
            'database.default' => 'pgsql',
            'cache.default' => 'array',
            'logging.default' => 'null',
            'tenancy' => [
                'tenant_model' => App\Models\Tenant::class,
                'bootstrappers' => [Stancl\Tenancy\Bootstrappers\DatabaseTenancyBootstrapper::class],
                'database' => [
                    'central_connection' => 'pgsql',
                    'template_tenant_connection' => null,
                    'prefix' => 'tenant_',
                    'suffix' => '',
                    'managers' => ['pgsql' => Stancl\Tenancy\TenantDatabaseManagers\PostgreSQLSchemaManager::class],
                ],
                'features' => [],
            ],
        ]);
    });
    $app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
    if (! $app->providerIsLoaded(Stancl\Tenancy\TenancyServiceProvider::class)) {
        throw new LogicException('stancl/tenancy is not registered.');
    }
    Event::listen(Stancl\Tenancy\Events\TenancyInitialized::class, Stancl\Tenancy\Listeners\BootstrapTenancy::class);
    Event::listen(Stancl\Tenancy\Events\TenancyEnded::class, Stancl\Tenancy\Listeners\RevertToCentralContext::class);
    $read = fn (string $name): array => json_decode(file_get_contents(__DIR__."/$name-rows.json"), true, flags: JSON_THROW_ON_ERROR);
    $jobs = $read('tenant-jobs');
    foreach ([...$jobs['create'], $jobs['php'][0], ...$read('tenant-relations')['create']] as $sql) {
        DB::statement($sql);
    }
    Route::middleware('api')->prefix('api')->controller(KeyOwnerController::class)->group(function () {
        foreach (['v1/key-owners' => [TenantFromAccessKey::class], 'v1/central/key-owners' => []] as $path => $middleware) {
            Route::middleware($middleware)->get("$path/{id}/tenant", 'tenant');
            Route::middleware($middleware)->get("$path/{id}/keys", 'keys');
            Route::middleware($middleware)->get($path, 'index');
        }
    });

    $kernel = $app->make(Illuminate\Contracts\Http\Kernel::class);
    $cases = [];
    foreach ([['/api/v1/central/key-owners', null], ['/api/v1/key-owners', 'south'], ['/api/v1/key-owners', 'north']] as [$at, $tenant]) {
        foreach (['', '/1/tenant', '/2/tenant', '/5/tenant', '/8/tenant', '/9/tenant', '/1/keys', '/2/keys', '/8/keys', '/9/keys'] as $path) {
            $server = ['HTTP_ACCEPT' => 'application/json'] + ($tenant === null ? [] : ['HTTP_X_ACCESS_KEY' => $tenant]);
            $request = Illuminate\Http\Request::create($at.$path, 'GET', server: $server);
            $response = $kernel->handle($request);
            $cases[] = [
                'tenant' => $tenant, 'path' => $at.$path, 'schema' => DB::scalar('SELECT current_schema()'),
                'status' => $response->getStatusCode(), 'body' => $response->getContent(),
            ];
            $kernel->terminate($request, $response);
            tenancy()->end();
        }
    }

    echo json_encode($cases, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n";
}
