<?php

namespace App\Providers;

use App\Models\User;
use Illuminate\Database\Eloquent\Relations\Relation;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        // Models cross the bridge as {"type": alias, "id": ...}.
        Relation::enforceMorphMap([
            'user' => User::class,
        ]);
    }
}
