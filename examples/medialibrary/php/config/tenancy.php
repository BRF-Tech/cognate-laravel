<?php

// stancl/tenancy for the example: one SQLite database per tenant (database/tenant_<id>.sqlite),
// switched by the database bootstrapper only. The bridge's `tenant` context
// (Cognate\Bridge\Context\StanclTenancy) initializes a tenant around each call that names it.

return [
    'tenant_model' => App\Models\Tenant::class,
    // A generator, even though the example names its tenants: without one, stancl treats the
    // key as auto-incrementing and replaces the given ID with the row number.
    'id_generator' => Stancl\Tenancy\UUIDGenerator::class,
    'domain_model' => Stancl\Tenancy\Database\Models\Domain::class,
    'central_domains' => ['127.0.0.1', 'localhost'],
    'bootstrappers' => [
        Stancl\Tenancy\Bootstrappers\DatabaseTenancyBootstrapper::class,
    ],
    'database' => [
        'central_connection' => env('DB_CONNECTION', 'sqlite'),
        'template_tenant_connection' => null,
        'prefix' => 'tenant_',
        'suffix' => '.sqlite',
        'managers' => [
            'sqlite' => Stancl\Tenancy\TenantDatabaseManagers\SQLiteDatabaseManager::class,
            'pgsql' => Stancl\Tenancy\TenantDatabaseManagers\PostgreSQLSchemaManager::class,
        ],
    ],
    'features' => [],
    'routes' => false,
    'migration_parameters' => [
        '--force' => true,
        '--path' => [database_path('migrations/tenant')],
        '--realpath' => true,
    ],
    'seeder_parameters' => [
        '--class' => 'DatabaseSeeder',
    ],
];
