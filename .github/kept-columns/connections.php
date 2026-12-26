<?php

// connections.php <laravel>: which connection PHP gives a model whose setting has no name, while
// another connection than the configured one is the default, as stancl/tenancy makes it in a tenant.
use App\Models\Berth;
use App\Models\Jetty;
use App\Models\Pier;
use App\Models\Slip;
use App\Models\Wharf;
use Illuminate\Contracts\Console\Kernel;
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
exit($other === 0 ? 0 : 1);
