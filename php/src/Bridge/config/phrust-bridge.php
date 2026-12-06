<?php

// Phrust for Laravel: the PHP side of the bridge to a Laravel Rust app. See docs/bridge.md.
// Publish with `php artisan vendor:publish --tag=phrust-bridge-config`.

return [

    // Off until you turn it on: with the bridge off, no /_phrust route exists.
    'enabled' => (bool) env('PHRUST_BRIDGE_ENABLED', false),

    // The routes live under /{prefix}/*.
    'prefix' => env('PHRUST_BRIDGE_PREFIX', '_phrust'),

    // The classes Laravel Rust may call. Each must carry #[Phrust\Bridge\Expose], and only its
    // methods that carry #[Expose] are callable.
    'services' => [
        // App\Bridge\MediaService::class,
    ],

    // Who may connect: 'unix' (a Unix-socket peer), 'loopback' (127.0.0.0/8, ::1), and CIDRs
    // for a private network, such as '10.0.0.0/8'. Requests with forwarding headers
    // (X-Forwarded-For, Forwarded, ...) are always refused.
    'allow' => ['unix', 'loopback'],

    // How far a request's timestamp may be from this server's clock, in seconds. Nonces are
    // remembered for twice as long.
    'max_skew' => (int) env('PHRUST_BRIDGE_MAX_SKEW', 30),

    // The largest request body accepted, in bytes.
    'max_body' => (int) env('PHRUST_BRIDGE_MAX_BODY', 1024 * 1024),

    // The cache store for nonces and Idempotency-Key results (null: the default store). It must
    // persist between requests and be shared by all workers: file, database, redis, memcached.
    'cache_store' => env('PHRUST_BRIDGE_CACHE_STORE'),

    // The most calls one `POST batch` may carry.
    'max_batch' => (int) env('PHRUST_BRIDGE_MAX_BATCH', 100),

    // How long a call's outcome is kept for its Idempotency-Key, in seconds.
    'idempotency_ttl' => (int) env('PHRUST_BRIDGE_IDEMPOTENCY_TTL', 600),

    // The largest files a call may carry (multipart), in bytes, on top of max_body. PHP's own
    // upload_max_filesize and post_max_size apply too.
    'max_upload' => (int) env('PHRUST_BRIDGE_MAX_UPLOAD', 64 * 1024 * 1024),

    // Queued calls (POST queue/dispatch -> BridgeJob@call). The connection must be asynchronous
    // (not `sync`). The Rust app may pick a queue from `queues` and lower or raise tries, timeout,
    // backoff and delay within the max_* limits; `max_lifetime` caps how long a job may wait and
    // retry before it expires.
    'queue' => [
        'connection' => env('PHRUST_BRIDGE_QUEUE_CONNECTION'),
        'queue' => env('PHRUST_BRIDGE_QUEUE'),
        'queues' => [],
        'tries' => 3,
        'max_tries' => 10,
        'timeout' => 60,
        'max_timeout' => 600,
        'backoff' => [5, 30, 120],
        'max_backoff' => 3600,
        'max_delay' => 86400,
        'max_lifetime' => (int) env('PHRUST_BRIDGE_QUEUE_MAX_LIFETIME', 86400),
    ],

    // PHP -> Rust callbacks (RustCallback, queued job outcomes, package events). `url` is the
    // Rust app: unix:///path.sock, http://127.0.0.1:port (plain HTTP only to loopback) or https://.
    'callback' => [
        'url' => env('PHRUST_BRIDGE_CALLBACK_URL'),
        'prefix' => env('PHRUST_BRIDGE_CALLBACK_PREFIX', '_phrust'),
        'timeout' => (float) env('PHRUST_BRIDGE_CALLBACK_TIMEOUT', 10),
        // RustCallback::queue(): the connection and queue (null: the defaults), tries and backoff.
        'connection' => env('PHRUST_BRIDGE_CALLBACK_CONNECTION'),
        'queue' => env('PHRUST_BRIDGE_CALLBACK_QUEUE'),
        'tries' => 8,
        'backoff' => [1, 5, 15, 60, 300],
        // Package events sent to the Rust app, always queued:
        //     Spatie\MediaLibrary\Conversions\Events\ConversionHasBeenCompletedEvent::class => [
        //         'name' => 'media.converted',
        //         'payload' => Phrust\Bridge\Callback\Payloads\MediaConversion::class,
        //     ],
        'events' => [],
    ],

    // http_forward: the path prefixes the Rust app may forward whole requests to, such as
    // '/admin' (a Filament panel) or '/livewire'. Empty: nothing is forwarded. A prefix matches
    // itself and the paths below it. The bridge's own prefix is never forwarded.
    'forward' => [
        'prefixes' => array_values(array_filter(array_map('trim', explode(',', (string) env('PHRUST_BRIDGE_FORWARD', ''))))),
        // The largest forwarded request body, in bytes (uploads included).
        'max_body' => (int) env('PHRUST_BRIDGE_FORWARD_MAX_BODY', 64 * 1024 * 1024),
    ],

    // The connector (docs/connector.md): the signed routing table this app accepts forwards by
    // (cognate-connector table sign), and the previous one while a deploy rolls. A forward that
    // names a table is accepted only for a route the table gives PHP, or with a fallback; a
    // forward without one is checked against forward.prefixes above.
    'connector' => [
        'table' => env('COGNATE_CONNECTOR_TABLE'),
        'previous_table' => env('COGNATE_CONNECTOR_PREVIOUS_TABLE'),
    ],

    // tenant_context: contexts Rust may resolve and run calls and forwarded requests in. Each
    // is a Phrust\Bridge\Context\ContextInitializer class, or an array with the initializer and
    // ContextResolver classes for extra keys:
    //
    //     'tenant' => Phrust\Bridge\Context\StanclTenancy::class,
    //     'tenant' => [
    //         'initializer' => Phrust\Bridge\Context\StanclTenancy::class,
    //         'resolvers' => ['api_key' => App\Phrust\TenantByApiKey::class],
    //     ],
    'contexts' => [],

    // adapter_call: the directory generated adapters read `inbox_file` arguments from (files
    // the Rust app wrote there, passed by name). Null: such arguments are refused.
    'inbox' => env('PHRUST_BRIDGE_INBOX'),

    'auth' => [
        // The guards POST /_phrust/auth/user may read; the first is the default. Session
        // guards only.
        'guards' => ['web'],

        // The user attributes sent to Rust, besides type and id. Attributes in the model's
        // $hidden (password, remember_token) are never sent, even when listed here.
        'attributes' => ['name', 'email'],
    ],

    'session' => [
        // The PHP session keys POST /_phrust/session/write may write (put or forget), one by
        // one: `cargo phrust generate` lists the keys it proved from the code in
        // phrust/php/phrust-bridge.php. Any other key refuses the whole write (403). There is no
        // pattern and no wildcard.
        'keys' => [],

        // The largest value one put may store, in bytes of JSON.
        'max_value' => 16384,
    ],

    // Package hosts PHP calls (docs/bridge-peers.md): another app that serves packages written
    // in its own language, such as a Laravel Go app's bridge.Host, by its name in call chains.
    // `url` follows the callback's rules (unix:///path.sock, http:// to loopback only, https://);
    // `audience` names the key the calls are signed with. The generated stubs
    // (`cargo phrust bridge generate --lang php`) call through Phrust\Bridge\Peer\PeerClient.
    //
    //     'go' => ['url' => 'unix:///run/app/go-packages.sock', 'audience' => 'laravel-go',
    //              'prefix' => '_phrust', 'timeout' => 10, 'retries' => 2],
    'peers' => [],

];
