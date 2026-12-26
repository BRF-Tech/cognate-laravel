<?php

// connections.php <laravel>: which connection PHP gives a model whose setting has no name, while
// another connection than the configured one is the default, as stancl/tenancy makes it in a tenant.
use App\Models\Berth;
use App\Models\Jetty;
use App\Models\Pier;
use App\Models\Slip;
use App\Models\Wharf;
use Illuminate\Contracts\Console\Kernel;
use Illuminate\Queue\Connectors\DatabaseConnector;
use Illuminate\Support\Facades\Cache;
use Illuminate\Support\Facades\DB;

require "$argv[1]/vendor/autoload.php";
$app = require "$argv[1]/bootstrap/app.php";
$app->make(Kernel::class)->bootstrap();
config(['database.connections.tenant' => ['driver' => 'sqlite', 'database' => ':memory:']]);
DB::setDefaultConnection('tenant');
$other = 0;
foreach ([Berth::class, Jetty::class, Pier::class, Slip::class, Wharf::class] as $class) {
    $model = new $class;
    $read = $model->getConnection()->getName();
    echo 'NAME ', json_encode($model->getConnectionName()), " reads $read\n";
    $other += (int) ($read !== 'tenant');
}
// The session's, the queue's and the cache's own connection.
foreach ([null, ''] as $name) {
    config(['session' => ['driver' => 'database', 'connection' => $name] + config('session')]);
    $app->make('session')->forgetDrivers();
    $handler = $app->make('session')->driver()->getHandler();
    $queue = (new DatabaseConnector($app->make('db')))->connect(['connection' => $name, 'table' => 'jobs', 'queue' => 'default']);
    foreach ([
        'session' => (fn () => $this->connection)->call($handler),
        'queue' => $queue->getDatabase(),
        'cache' => Cache::build(['driver' => 'database', 'connection' => $name, 'table' => 'cache'])->getStore()->getConnection(),
    ] as $store => $connection) {
        $read = $connection->getName();
        echo 'NAME ', json_encode($name), " of the $store reads $read\n";
        $other += (int) ($read !== 'tenant');
    }
}
exit($other === 0 ? 0 : 1);
