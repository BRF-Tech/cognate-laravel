<?php

namespace App\Providers;

use App\Events\PostPublished;
use App\Listeners\QueuePostDigest;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Facades\Event;
use Illuminate\Support\ServiceProvider;

class AppServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        //
    }

    public function boot(): void
    {
        // An app with its own lazy-loading policy: cognate-facts' recorder must still see
        // the violations (it registers after every provider has booted).
        Model::preventLazyLoading(! $this->app->isProduction());
        Model::handleLazyLoadingViolationUsing(static function (Model $model, string $relation): void {
            logger()->warning('Lazy loading '.$relation.' on '.$model::class);
        });

        // Event discovery finds the listener in app/Listeners too: the dispatcher holds it twice.
        Event::listen(PostPublished::class, QueuePostDigest::class);
    }
}
