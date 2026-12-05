<?php

namespace App\Providers;

use App\Models\Beacon;
use App\Models\Hull;
use App\Models\Mooring;
use App\Models\Quay;
use App\Models\Warden;
use App\Observers\LogbookObserver;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        //
    }

    public function boot(): void
    {
        // The harbour's logbook keeps a line for every create and update of these.
        foreach ([
            Quay::class,
            Mooring::class,
            Warden::class,
            Beacon::class,
            Hull::class,
        ] as $model) {
            $model::observe(LogbookObserver::class);
        }
    }
}
