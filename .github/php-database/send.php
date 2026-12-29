<?php

// send.php <laravel> <parcel> <label> <late>: PHP's application sends the jobs of its label and late routes.
require $argv[1].'/vendor/autoload.php';
$app = require $argv[1].'/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
foreach (array_filter(explode(',', $argv[3])) as $label) {
    App\Jobs\MarkLabel::dispatch($label, (int) $argv[2]);
}
foreach (array_filter(explode(',', $argv[4] ?? '')) as $label) {
    App\Jobs\MarkLate::dispatch($label, (int) $argv[2]);
}
