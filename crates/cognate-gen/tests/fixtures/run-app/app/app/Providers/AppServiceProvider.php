<?php

namespace App\Providers;

use App\Models\Board;
use App\Models\Label;
use App\Observers\ChangeLog;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        //
    }

    public function boot(): void
    {
        foreach ([
            Board::class,
            Label::class,
        ] as $model) {
            $model::observe(ChangeLog::class);
        }
    }
}
