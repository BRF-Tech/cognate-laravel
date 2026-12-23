<?php

return [
    'paths' => ['harbour/*'],
    'allowed_methods' => ['GET', 'POST'],
    'allowed_origins' => ['https://quay.example', 'https://*.pier.example'],
    'allowed_origins_patterns' => [],
    'allowed_headers' => ['*'],
    'exposed_headers' => ['X-Tide'],
    'max_age' => 600,
    'supports_credentials' => true,
];
