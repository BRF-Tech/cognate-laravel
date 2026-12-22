<?php

namespace App\Providers;

use App\Events\PostPublished;
use App\Listeners\QueuePostDigest;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Http\Middleware\SetCacheHeaders;
use Illuminate\Support\Facades\Event;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\ServiceProvider;
use RuntimeException;

class AppServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        // The php-facts test's fail-closed run: an app that doesn't boot at all.
        if (getenv('COGNATE_FIXTURE_BOOT_FAILS') === '1') {
            throw new RuntimeException('The fixture app does not boot (COGNATE_FIXTURE_BOOT_FAILS=1).');
        }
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

        // What a provider adds to the router's middleware: a web request keeps it, since the HTTP
        // kernel, which writes the groups and aliases, is built before the providers boot.
        Route::pushMiddlewareToGroup('api', SetCacheHeaders::class);
        Route::aliasMiddleware('fixture.cache', SetCacheHeaders::class);
    }
}
