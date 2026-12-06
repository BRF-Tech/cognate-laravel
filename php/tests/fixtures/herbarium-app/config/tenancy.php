<?php

use Stancl\Tenancy\Bootstrappers\DatabaseTenancyBootstrapper;
use Stancl\Tenancy\TenantDatabaseManagers\MySQLDatabaseManager;
use Stancl\Tenancy\TenantDatabaseManagers\PostgreSQLSchemaManager;
use Stancl\Tenancy\TenantDatabaseManagers\SQLiteDatabaseManager;

return [

    'tenant_model' => \App\Models\Herbarium::class,

    // stancl's default. The tests give each herbarium its key; without a generator the tenant
    // model's key is an incrementing integer, and `sample` would read as 0.
    'id_generator' => Stancl\Tenancy\UUIDGenerator::class,

    // A tenant's queries run in its own PostgreSQL schema, tenant_<key>.
    'bootstrappers' => [
        DatabaseTenancyBootstrapper::class,
    ],

    'database' => [
        'central_connection' => env('DB_CONNECTION', 'pgsql'),
        'template_tenant_connection' => null,
        'prefix' => 'tenant_',
        'suffix' => '',
        'managers' => [
            'sqlite' => SQLiteDatabaseManager::class,
            'mysql' => MySQLDatabaseManager::class,
            'pgsql' => PostgreSQLSchemaManager::class,
        ],
    ],

];
