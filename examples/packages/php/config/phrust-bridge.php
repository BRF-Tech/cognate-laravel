<?php

// The package matrix's bridge settings: the generated adapters, /auth forwarded (socialite's
// redirect), the default everything else.

return [
    'enabled' => (bool) env('PHRUST_BRIDGE_ENABLED', true),
    'prefix' => '_phrust',
    'services' => [
        // adapter_call: generated from ../phrust/bridge-adapters.json.
        ...require __DIR__.'/../app/Phrust/Adapters/services.php',
    ],
    'allow' => ['unix', 'loopback'],
    'max_skew' => 30,
    'max_body' => 1024 * 1024,
    'max_upload' => 16 * 1024 * 1024,
    'cache_store' => env('PHRUST_BRIDGE_CACHE_STORE', 'file'),
    'idempotency_ttl' => 600,
    'forward' => [
        'prefixes' => ['/auth'],
        'max_body' => 1024 * 1024,
    ],
    'contexts' => [],
    'inbox' => null,
    'auth' => [
        'guards' => ['web'],
        'attributes' => ['name', 'email'],
    ],
];
