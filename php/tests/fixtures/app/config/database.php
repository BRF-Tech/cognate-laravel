<?php

// Merged into the framework's database config (its `connections`): the connection the tenancy
// config names as central, on the same database as the default connection.
return [
    'connections' => [
        'central' => [
            'driver' => 'sqlite',
            'url' => env('DB_URL'),
            'database' => env('DB_DATABASE', database_path('database.sqlite')),
            'prefix' => '',
            'foreign_key_constraints' => env('DB_FOREIGN_KEYS', true),
        ],
    ],
];
