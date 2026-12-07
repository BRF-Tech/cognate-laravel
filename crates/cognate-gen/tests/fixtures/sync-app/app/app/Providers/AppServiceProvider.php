<?php

namespace App\Providers;

use App\Models\Seedling;
use App\Models\Station;
use App\Observers\GrowthLedger;
use App\Observers\SeedlingObserver;
use App\Observers\StationObserver;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        //
    }

    public function boot(): void
    {
        Seedling::observe([SeedlingObserver::class, GrowthLedger::class]);
        Station::observe(StationObserver::class);
    }
}
