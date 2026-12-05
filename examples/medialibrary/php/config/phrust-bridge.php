<?php

// The example's bridge settings: the package defaults (php/src/Bridge/config/phrust-bridge.php)
// with the example's services, forwarded prefixes and tenant context.

return [
    'enabled' => (bool) env('PHRUST_BRIDGE_ENABLED', true),
    'prefix' => env('PHRUST_BRIDGE_PREFIX', '_phrust'),
    'services' => [
        App\Bridge\MediaService::class,
        App\Bridge\DiagnosticsService::class,
        App\Bridge\NotesService::class,
        App\Bridge\AccountService::class,
        App\Bridge\FilesService::class,
        // adapter_call: generated from ../phrust/bridge-adapters.json.
        ...require __DIR__.'/../app/Phrust/Adapters/services.php',
    ],
    'allow' => array_values(array_filter(array_map('trim', explode(',', (string) env('PHRUST_BRIDGE_ALLOW', 'unix,loopback'))))),
    'max_skew' => (int) env('PHRUST_BRIDGE_MAX_SKEW', 30),
    'max_body' => (int) env('PHRUST_BRIDGE_MAX_BODY', 1024 * 1024),
    'cache_store' => env('PHRUST_BRIDGE_CACHE_STORE', 'file'),
    'idempotency_ttl' => (int) env('PHRUST_BRIDGE_IDEMPOTENCY_TTL', 600),
    'max_upload' => (int) env('PHRUST_BRIDGE_MAX_UPLOAD', 64 * 1024 * 1024),

    // Queued calls: the app's queue connection (database in the e2e run), and a named queue the
    // Rust app may choose.
    'queue' => [
        'connection' => env('PHRUST_BRIDGE_QUEUE_CONNECTION'),
        'queue' => null,
        'queues' => ['bridge'],
        'tries' => 3,
        'max_tries' => 5,
        'timeout' => 60,
        'max_timeout' => 300,
        'backoff' => [1, 2, 4],
        'max_backoff' => 60,
        'max_delay' => 3600,
        'max_lifetime' => 86400,
    ],

    // PHP -> Rust callbacks: the example's Rust app (e2e.sh serves it on loopback), and the
    // medialibrary event it listens to.
    'callback' => [
        'url' => env('PHRUST_BRIDGE_CALLBACK_URL'),
        'prefix' => '_phrust',
        'timeout' => 10.0,
        'connection' => null,
        'queue' => null,
        'tries' => 5,
        'backoff' => [1, 2, 5],
        'events' => [
            Spatie\MediaLibrary\Conversions\Events\ConversionHasBeenCompletedEvent::class => [
                'name' => 'media.converted',
                'payload' => Phrust\Bridge\Callback\Payloads\MediaConversion::class,
            ],
        ],
    ],

    // http_forward: /panel (the example's "package" routes) and Livewire's endpoints, whose
    // prefix Livewire 4 derives from APP_KEY (Livewire's HandleRequests\EndpointResolver).
    'forward' => [
        'prefixes' => ['/panel', '/livewire-'.substr(hash('sha256', (string) env('APP_KEY').'livewire-endpoint'), 0, 8)],
        'max_body' => (int) env('PHRUST_BRIDGE_FORWARD_MAX_BODY', 64 * 1024 * 1024),
    ],

    // tenant_context: stancl/tenancy tenants.
    'contexts' => [
        'tenant' => Phrust\Bridge\Context\StanclTenancy::class,
    ],

    // adapter_call: `inbox_file` arguments are files the Rust app wrote here.
    'inbox' => env('MEDIA_EXAMPLE_INBOX', storage_path('app/inbox')),

    'auth' => [
        'guards' => ['web'],
        'attributes' => ['name', 'email'],
    ],
];
