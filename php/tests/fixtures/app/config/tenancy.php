<?php

use App\Models\Totem;

// A stancl/tenancy-style config, read as plain config (the package isn't installed). cognate-facts
// takes the tenant migrations from migration_parameters, the central connection's name from
// database.central_connection, and the tenant model as a central model.
return [
    'tenant_model' => Totem::class,

    'database' => [
        'central_connection' => 'central',
    ],

    'migration_parameters' => [
        '--force' => true,
        '--path' => [database_path('tenant')],
        '--realpath' => true,
    ],
];
