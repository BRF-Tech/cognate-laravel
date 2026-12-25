<?php

namespace App\Providers;

use App\Weaving\PatternBook;
use App\Weaving\Patterns\PlainPattern;
use App\Weaving\Patterns\TwillPattern;
use Illuminate\Support\ServiceProvider;

class DockServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        $this->app->singleton(PatternBook::class);
    }

    public function boot(): void
    {
        $this->loadViewsFrom(__DIR__.'/../../resources/dock', 'dock');
        $this->app->make(PatternBook::class)->add(new PlainPattern);
        $this->app->make(PatternBook::class)->add(new TwillPattern);
    }
}
