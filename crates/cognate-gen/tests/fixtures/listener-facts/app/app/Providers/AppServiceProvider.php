<?php

namespace App\Providers;

use App\Models\ByClosure;
use App\Models\Observed;
use App\Models\OnRead;
use App\Observers\NoteObserver;
use App\Support\Listeners;
use Illuminate\Support\Facades\Event;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        ByClosure::creating(fn ($model) => $model->stamp = 'set');
        Event::listen('eloquent.saving: App\Models\ByName', fn ($model) => $model->stamp = 'set');
        Listeners::register();
        OnRead::retrieved(fn ($model) => $model->stamp = 'read');
        Observed::observe(NoteObserver::class);
    }
}
