<?php

namespace App\Providers;

use App\Models\Pot;
use App\Models\Urn;
use App\Observers\PotObserver;
use App\Observers\UrnObserver;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        Urn::observe(UrnObserver::class);
        Pot::observe(PotObserver::class);
    }
}
