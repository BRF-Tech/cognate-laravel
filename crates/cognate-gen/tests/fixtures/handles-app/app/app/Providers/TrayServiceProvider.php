<?php

namespace App\Providers;

use App\Services\Handles\Tray;
use Illuminate\Support\ServiceProvider;

class TrayServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        $this->app->singleton(Tray::class);
    }

    public function boot(): void
    {
        $this->app->make(Tray::class)->bump();
    }
}
