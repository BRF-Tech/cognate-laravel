<?php

declare(strict_types=1);

namespace Cognate\Diff;

use Illuminate\Support\ServiceProvider;

/**
 * Auto-discovered by Laravel. Does nothing in an ordinary install:
 *
 *  - with COGNATE_DIFF_RECORD set (by `cognate-diff record`, in a work copy), RecordRequests
 *    goes first in the global middleware stack;
 *  - in a replay copy (COGNATE_DIFF_REPLAY=1, not production, a valid `.cognate-diff-replay`
 *    marker: see ReplayGuard), ActAs goes first in the global stack, CSRF verification is
 *    turned off and outgoing HTTP calls through Laravel's client are refused.
 *
 * Why CSRF is off in a replay copy instead of a fresh token: the recorded requests come from
 * the app's feature tests, and Laravel never verifies CSRF in tests (runningUnitTests()), so
 * the recorded requests carry no valid token. Turning verification off keeps the replayed
 * request what the app saw in the test. The marker and the request checks keep it to the copy.
 */
final class DiffServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        if (RecordRequests::directoryFromEnvironment() !== null) {
            $this->prependGlobal(RecordRequests::class);
            // The config the app booted with (every provider registered and booted), with what
            // its deferred providers add (read from a fresh copy of the app in another process,
            // once): what a test changes after this (`config([...])`) is recorded with each
            // request, the app's own paths as tokens.
            $this->app->booted(static function ($app): void {
                $base = (string) $app->basePath();
                [$deferred, $problem] = RecordRequests::deferredConfig($base);
                $spellings = static fn (string $path): array => array_values(array_unique(array_filter([$path, (string) realpath($path)], static fn (string $p): bool => $p !== '')));
                RecordRequests::rememberBootConfig((array) $app['config']->all(), $deferred, $spellings((string) $app->storagePath()), $spellings($base), $problem);
            });
        }

        $env = $_SERVER[ReplayGuard::ENV] ?? getenv(ReplayGuard::ENV);
        if (ReplayGuard::processProblem($this->app->basePath(), is_string($env) ? $env : null, (string) $this->app->environment()) !== null) {
            return;
        }
        $marker = ReplayGuard::readMarker($this->app->basePath());
        if (! is_array($marker)) {
            return;
        }

        $this->app->bind(ActAs::class, static fn (): ActAs => new ActAs($marker['token']));
        $this->prependGlobal(ActAs::class);
        $this->forwardedRequestsFirst();

        $csrf = \Illuminate\Foundation\Http\Middleware\VerifyCsrfToken::class;
        if (class_exists($csrf) && method_exists($csrf, 'except')) {
            $csrf::except(['*']);
        }
        if (class_exists(\Illuminate\Support\Facades\Http::class) && method_exists(\Illuminate\Http\Client\Factory::class, 'preventStrayRequests')) {
            \Illuminate\Support\Facades\Http::preventStrayRequests();
        }
    }

    /**
     * The bridge's ForwardedRequests (http_forward) must run before ActAs: it turns a forwarded
     * request back into the browser's request, with the replay headers the Rust app signed into
     * the envelope, and only then can ActAs check and apply them.
     */
    private function forwardedRequestsFirst(): void
    {
        $forwarded = \Cognate\Bridge\Http\ForwardedRequests::class;
        $kernel = $this->app->make(\Illuminate\Contracts\Http\Kernel::class);
        if (! method_exists($kernel, 'getGlobalMiddleware') || ! method_exists($kernel, 'setGlobalMiddleware')) {
            return;
        }
        $stack = $kernel->getGlobalMiddleware();
        if (! in_array($forwarded, $stack, true)) {
            return;
        }
        $rest = [];
        foreach ($stack as $middleware) {
            if ($middleware !== $forwarded) {
                $rest[] = $middleware;
            }
        }
        $kernel->setGlobalMiddleware(array_merge([$forwarded], $rest));
    }

    private function prependGlobal(string $middleware): void
    {
        $kernel = $this->app->make(\Illuminate\Contracts\Http\Kernel::class);
        if (method_exists($kernel, 'hasMiddleware') && $kernel->hasMiddleware($middleware)) {
            return;
        }
        if (method_exists($kernel, 'prependMiddleware')) {
            $kernel->prependMiddleware($middleware);
        }
    }
}
