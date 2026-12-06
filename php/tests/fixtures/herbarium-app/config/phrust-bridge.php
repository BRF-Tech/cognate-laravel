<?php

// The Laravel Rust app asks this app for the tenant a request initializes (tenant_context):
// phrust-gen writes the same entry into the generated crate's phrust/php/phrust-bridge.php.
return [

    'contexts' => [
        'tenant' => \Phrust\Bridge\Context\StanclTenancy::class,
    ],

];
