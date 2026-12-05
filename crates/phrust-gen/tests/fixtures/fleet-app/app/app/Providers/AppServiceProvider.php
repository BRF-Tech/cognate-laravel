<?php

namespace App\Providers;

use App\Models\Depot;
use App\Observers\DepotObserver;
use App\Shipping\TariffBook;
use App\Shipping\Tariffs\RushTariff;
use App\Shipping\Tariffs\StandardTariff;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        $this->app->singleton(TariffBook::class);
    }

    public function boot(): void
    {
        $this->app->make(TariffBook::class)->add(new StandardTariff);
        $this->app->make(TariffBook::class)->add(new RushTariff);
        Depot::observe(DepotObserver::class);
    }
}
