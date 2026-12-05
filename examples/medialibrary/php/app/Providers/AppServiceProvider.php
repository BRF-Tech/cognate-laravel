<?php

namespace App\Providers;

use App\Models\Post;
use App\Models\User;
use Illuminate\Database\Eloquent\Relations\Relation;
use Illuminate\Support\ServiceProvider;
use Spatie\MediaLibrary\MediaCollections\Models\Media;

class AppServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        // Models cross the bridge as {"type": alias, "id": ...}, and `media.model_type` holds the
        // alias too, so the Rust side never sees a PHP class name.
        Relation::enforceMorphMap([
            'post' => Post::class,
            'user' => User::class,
            'media' => Media::class,
        ]);
    }
}
