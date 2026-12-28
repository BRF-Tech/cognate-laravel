<?php

// The example's bridge settings: the package defaults (php/src/Bridge/config/cognate-bridge.php)
// with the example's services, forwarded prefixes and tenant context.

return [
    'enabled' => (bool) env('COGNATE_BRIDGE_ENABLED', true),
    'prefix' => env('COGNATE_BRIDGE_PREFIX', '_cognate-bridge'),
    'services' => [
        App\Bridge\MediaService::class,
        App\Bridge\DiagnosticsService::class,
        App\Bridge\NotesService::class,
        App\Bridge\AccountService::class,
        App\Bridge\FilesService::class,
        // adapter_call: generated from ../cognate/bridge-adapters.json.
        ...require __DIR__.'/../app/Cognate/Adapters/services.php',
    ],
    'allow' => array_values(array_filter(array_map('trim', explode(',', (string) env('COGNATE_BRIDGE_ALLOW', 'unix,loopback'))))),
    'max_skew' => (int) env('COGNATE_BRIDGE_MAX_SKEW', 30),
    'max_body' => (int) env('COGNATE_BRIDGE_MAX_BODY', 1024 * 1024),
    'cache_store' => env('COGNATE_BRIDGE_CACHE_STORE', 'file'),
    'idempotency_ttl' => (int) env('COGNATE_BRIDGE_IDEMPOTENCY_TTL', 600),
    'max_upload' => (int) env('COGNATE_BRIDGE_MAX_UPLOAD', 64 * 1024 * 1024),

    // Queued calls: the app's queue connection (database in the e2e run), and a named queue the
    // Rust app may choose.
    'queue' => [
        'connection' => env('COGNATE_BRIDGE_QUEUE_CONNECTION'),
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
        'url' => env('COGNATE_BRIDGE_CALLBACK_URL'),
        'prefix' => '_cognate-bridge',
        'timeout' => 10.0,
        'connection' => null,
        'queue' => null,
        'tries' => 5,
        'backoff' => [1, 2, 5],
        'events' => [
            Spatie\MediaLibrary\Conversions\Events\ConversionHasBeenCompletedEvent::class => [
                'name' => 'media.converted',
                'payload' => Cognate\Bridge\Callback\Payloads\MediaConversion::class,
            ],
        ],
    ],

    // http_forward: /panel (the example's "package" routes) and Livewire's endpoints, whose
    // prefix Livewire 4 derives from APP_KEY (Livewire's HandleRequests\EndpointResolver).
    'forward' => [
        'prefixes' => ['/panel', '/livewire-'.substr(hash('sha256', (string) env('APP_KEY').'livewire-endpoint'), 0, 8)],
        'max_body' => (int) env('COGNATE_BRIDGE_FORWARD_MAX_BODY', 64 * 1024 * 1024),
        'guard' => filter_var(env('COGNATE_BRIDGE_FORWARD_GUARD', true), FILTER_VALIDATE_BOOL, FILTER_NULL_ON_FAILURE) ?? true,
        'form_max_body' => (int) env('COGNATE_BRIDGE_FORWARD_FORM_MAX_BODY', 2097152),
        'json_depth' => (int) env('COGNATE_BRIDGE_FORWARD_JSON_DEPTH', 64),
        'policy' => env('COGNATE_BRIDGE_FORWARD_POLICY', ''),
        'headers' => env('COGNATE_BRIDGE_FORWARD_HEADERS', ''),
        'raw' => env('COGNATE_BRIDGE_FORWARD_RAW', 'POST /panel/whoami'),
        'uploads' => env('COGNATE_BRIDGE_FORWARD_UPLOADS', 'POST /panel/upload'),
    ],

    // tenant_context: stancl/tenancy tenants.
    'contexts' => [
        'tenant' => Cognate\Bridge\Context\StanclTenancy::class,
    ],

    // adapter_call: `inbox_file` arguments are files the Rust app wrote here.
    'inbox' => env('MEDIA_EXAMPLE_INBOX', storage_path('app/inbox')),

    'auth' => [
        'guards' => ['web'],
        'attributes' => ['name', 'email'],
    ],

    // session/write: none, except the keys e2e.sh names for the go/ module's end-to-end tests.
    'session' => [
        'keys' => array_values(array_filter(explode(',', (string) env('MEDIA_EXAMPLE_SESSION_KEYS', '')))),
    ],
];
