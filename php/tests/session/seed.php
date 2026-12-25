<?php

declare(strict_types=1);

// php seed.php <app>: the member every visitor of cases.php is a copy of.

require $argv[1].'/vendor/autoload.php';
$laravel = require $argv[1].'/bootstrap/app.php';
$laravel->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

App\Models\User::forceCreate([
    'name' => 'Ada "the keys" Night',
    'email' => 'ada@example.com',
    'email_verified_at' => '2026-01-02 03:04:05',
    'password' => 'password',
]);
