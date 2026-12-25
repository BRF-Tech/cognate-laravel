<?php

namespace App\Providers;

use Illuminate\Support\ServiceProvider;

class DockServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        $this->loadViewsFrom(__DIR__.'/../../resources/dock', 'dock');
    }
}
