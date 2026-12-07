<?php

namespace App\Providers;

use App\Models\Post;
use Illuminate\Database\Eloquent\Relations\Relation;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        $this->app->singleton('tenant', fn () => (object) ['id' => 1]);
    }

    public function boot(): void
    {
        Relation::enforceMorphMap(['post' => Post::class]);
    }
}
