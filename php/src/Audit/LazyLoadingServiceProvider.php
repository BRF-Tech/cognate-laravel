<?php

declare(strict_types=1);

namespace Cognate\Audit;

use Illuminate\Support\ServiceProvider;

/**
 * Auto-discovered by Laravel. Does nothing unless COGNATE_LAZY_LOADING_LOG is set,
 * then records lazy loading (see LazyLoadingRecorder).
 *
 * Registers once the app has booted: package providers boot before the app's own, and an
 * app that calls Model::preventLazyLoading() or handleLazyLoadingViolationUsing() in its
 * AppServiceProvider would otherwise replace the recorder.
 */
final class LazyLoadingServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        $basePath = $this->app->basePath();
        $this->app->booted(static function () use ($basePath): void {
            LazyLoadingRecorder::registerFromEnvironment($basePath);
        });
    }
}
