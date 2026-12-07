<?php

namespace App\Providers;

use App\Events\PaymentSettled;
use App\Listeners\WriteLedgerNote;
use Illuminate\Support\Facades\Event;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        Event::listen(PaymentSettled::class, WriteLedgerNote::class);
    }
}
