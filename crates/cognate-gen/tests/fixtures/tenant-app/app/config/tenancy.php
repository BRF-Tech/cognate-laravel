<?php

use Stancl\Tenancy\Bootstrappers\DatabaseTenancyBootstrapper;
use Stancl\Tenancy\Bootstrappers\QueueTenancyBootstrapper;

return [

    'tenant_model' => \App\Models\Tenant::class,

    // The package's own setting: where the tenants are, in a tenant too.
    'database' => [
        'central_connection' => env('DB_CONNECTION', 'central'),
    ],

    // A queued job carries the tenant it was queued in and runs in it.
    'bootstrappers' => [
        DatabaseTenancyBootstrapper::class,
        QueueTenancyBootstrapper::class,
    ],

];
