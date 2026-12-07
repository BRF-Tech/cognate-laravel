<?php

// The Laravel Rust app asks this app for the tenant a request initializes (tenant_context):
// cognate-gen writes the same entry into the generated crate's cognate/php/cognate-bridge.php.
return [

    'contexts' => [
        'tenant' => \Cognate\Bridge\Context\StanclTenancy::class,
    ],

];
