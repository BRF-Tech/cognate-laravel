<?php

namespace App\Providers;

use App\Models\Pondlet;
use Illuminate\Support\ServiceProvider;

/** Adds a global scope to a model from outside its class. */
class AppServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        Pondlet::addGlobalScope('live', fn ($query) => $query->where('live', 1));
    }
}
