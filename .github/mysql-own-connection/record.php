<?php

/*
 * Writes answers.json: what Laravel and stancl/tenancy 3 answer BuoyController outside a tenant and
 * in two of them, and the rows of the three databases after each request. Run it from the directory
 * of a Laravel app with stancl/tenancy (nothing in it is changed, and the app itself isn't started),
 * with DB_HOST, DB_PORT, DB_USERNAME and DB_PASSWORD of a MySQL 8.4 server that has the empty
 * databases buoys_central, buoys_north and buoys_south:
 *
 *   php .github/mysql-own-connection/record.php > .github/mysql-own-connection/answers.json
 *
 * .github/scripts/test-mysql.sh asks the generated applications the same (mysql-tenants.rs and .go).
 */

namespace {
    require getcwd().'/vendor/autoload.php';
    error_reporting(E_ALL & ~E_DEPRECATED);
}

namespace Recorder {
    use Stancl\Tenancy\Contracts\TenantWithDatabase;
    use Stancl\Tenancy\Database\Concerns\HasDatabase;

    class Tenant extends \Stancl\Tenancy\Database\Models\Tenant implements TenantWithDatabase
    {
        use HasDatabase;
    }
}

namespace {
    use App\Http\Controllers\BuoyController;
    use Illuminate\Contracts\Http\Kernel;
    use Illuminate\Foundation\Application;
    use Illuminate\Http\Request;
    use Illuminate\Support\Facades\Route;
    use Recorder\Tenant;

    foreach (['Buoy', 'Raft', 'BuoyController'] as $file) {
        require __DIR__."/$file.php";
    }
    $base = sys_get_temp_dir().'/mysql-own-connection-'.getmypid();
    foreach (['bootstrap/cache', 'config', 'storage/framework/views', 'storage/logs'] as $dir) {
        mkdir("$base/$dir", 0777, true);
    }
    $db = new PDO('mysql:host='.getenv('DB_HOST').';port='.getenv('DB_PORT').';charset=utf8mb4', getenv('DB_USERNAME'), getenv('DB_PASSWORD'));
    $rows = [
        'central' => "(1, 'north', NULL), (2, 'south', 1), (3, 'gone', 1)",
        'north' => "(1, 'n1', NULL), (2, 'n2', 1)",
        'south' => "(1, 's1', NULL)",
    ];
    foreach ($rows as $name => $_) {
        $db->exec("CREATE TABLE buoys_$name.buoys (id BIGINT UNSIGNED PRIMARY KEY AUTO_INCREMENT, name VARCHAR(255) NOT NULL, buoy_id BIGINT UNSIGNED NULL)");
    }
    $db->exec('CREATE TABLE buoys_central.tenants (id VARCHAR(255) PRIMARY KEY, data JSON NULL, created_at TIMESTAMP NULL, updated_at TIMESTAMP NULL)');
    $db->exec("INSERT INTO buoys_central.tenants (id) VALUES ('north'), ('south')");

    $app = Application::configure($base)->withExceptions(fn ($e) => $e->dontReport(RuntimeException::class))->create();
    $app->afterBootstrapping(Illuminate\Foundation\Bootstrap\LoadConfiguration::class, function () {
        config([
            'app.key' => 'base64:'.base64_encode(str_repeat('k', 32)),
            'app.debug' => false,
            'database.default' => 'mysql',
            'database.connections.mysql' => [
                'driver' => 'mysql', 'host' => getenv('DB_HOST'), 'port' => getenv('DB_PORT'), 'database' => 'buoys_central',
                'username' => getenv('DB_USERNAME'), 'password' => getenv('DB_PASSWORD'),
                'charset' => 'utf8mb4', 'collation' => 'utf8mb4_unicode_ci', 'prefix' => '', 'strict' => true,
            ],
            'cache.default' => 'array',
            'session.driver' => 'array',
            'tenancy' => [
                'tenant_model' => Tenant::class,
                'bootstrappers' => [Stancl\Tenancy\Bootstrappers\DatabaseTenancyBootstrapper::class],
                'database' => [
                    'central_connection' => 'mysql',
                    'template_tenant_connection' => null,
                    'prefix' => 'buoys_',
                    'suffix' => '',
                    'managers' => ['mysql' => Stancl\Tenancy\TenantDatabaseManagers\MySQLDatabaseManager::class],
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

    $kernel = $app->make(Kernel::class);
    $kernel->bootstrap();
    Route::aliasMiddleware('harbor', function ($request, $next) {
        if ($name = $request->header('X-Harbor')) {
            tenancy()->initialize($name);
        }

        return $next($request);
    });
    $answers = [];
    foreach ([null, 'north', 'south'] as $harbor) {
        foreach (get_class_methods(BuoyController::class) as $action) {
            foreach ($rows as $name => $values) {
                $db->exec("TRUNCATE buoys_$name.buoys");
                $db->exec("INSERT INTO buoys_$name.buoys VALUES $values");
            }
            $uri = '/'.($harbor ?? 'open')."/$action";
            Route::post($uri, [BuoyController::class, $action])->middleware('harbor');
            $server = ['HTTP_ACCEPT' => 'application/json'] + ($harbor === null ? [] : ['HTTP_X_HARBOR' => $harbor]);
            $response = $kernel->handle(Request::create($uri, 'POST', server: $server));
            tenancy()->end();
            $left = [];
            foreach ($rows as $name => $_) {
                $left[$name] = $db->query("SELECT GROUP_CONCAT(CONCAT_WS(' ', id, name, buoy_id) ORDER BY id) FROM buoys_$name.buoys")->fetchColumn();
            }
            $answers[] = [
                'harbor' => $harbor, 'action' => $action, 'status' => $response->getStatusCode(),
                'body' => $response->getContent(), 'rows' => $left,
            ];
        }
    }

    echo json_encode([
        'laravel' => $app->version(),
        'stancl' => Composer\InstalledVersions::getPrettyVersion('stancl/tenancy'),
        'answers' => $answers,
    ], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR), "\n";
}
