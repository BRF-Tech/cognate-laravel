<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Illuminate\Contracts\Debug\ExceptionHandler;
use Illuminate\Contracts\Events\Dispatcher;
use Illuminate\Contracts\Foundation\CachesConfiguration;
use Illuminate\Contracts\Http\Kernel as HttpKernel;
use Illuminate\Http\Request;
use Illuminate\Routing\Events\RouteMatched;
use Illuminate\Support\Facades\Queue;
use Illuminate\Support\Facades\Route;
use Illuminate\Support\ServiceProvider;
use Cognate\Bridge\Callback\CallbackTransport;
use Cognate\Bridge\Callback\CurlTransport;
use Cognate\Bridge\Callback\EventCallbacks;
use Cognate\Bridge\Console\SchemaCommand;
use Cognate\Bridge\Context\Contexts;
use Cognate\Bridge\Http\BridgeController;
use Cognate\Bridge\Http\ForwardedRequests;
use Cognate\Bridge\Http\ForwardGuard;
use Cognate\Bridge\Http\VerifyBridgeRequest;
use Cognate\Bridge\Peer\CurlPeerTransport;
use Cognate\Bridge\Peer\PeerTransport;
use Cognate\Bridge\Queue\BridgeJob;
use Throwable;

/**
 * Auto-discovered by Laravel. Adds the /_cognate-bridge routes only when `cognate-bridge.enabled` is on
 * (COGNATE_BRIDGE_ENABLED=true), and the `cognate:schema` command either way.
 *
 * The routes run outside the `web` and `api` groups: no session, no CSRF, no auth middleware,
 * only VerifyBridgeRequest. The bridge reads the raw body, so global middleware that edit input
 * (TrimStrings, ConvertEmptyStringsToNull) can't change arguments.
 *
 * Forwarded requests (`/{prefix}/forward/...`, http_forward) are handled by ForwardedRequests,
 * prepended to the kernel's global middleware: it restores the original request before routing,
 * so the app's own routes and middleware handle it.
 */
final class BridgeServiceProvider extends ServiceProvider
{
    public function register(): void
    {
        // mergeConfigFrom() fills only the first level: a file that has some keys of `forward`, as the
        // generated one does, would lose the rest and the variables they read.
        if (! $this->app instanceof CachesConfiguration || ! $this->app->configurationIsCached()) {
            $config = $this->app->make('config');
            $config->set('cognate-bridge', self::fill((array) $config->get('cognate-bridge', []), require __DIR__.'/config/cognate-bridge.php'));
        }

        $this->app->singleton(ServiceRegistry::class, fn ($app) => new ServiceRegistry(
            array_values((array) $app['config']->get('cognate-bridge.services', [])),
        ));
        // Per request under Octane and FrankenPHP's worker mode: the entered contexts never
        // outlive their request.
        $this->app->scoped(Contexts::class);
        $this->app->bindIf(CallbackTransport::class, CurlTransport::class);
        $this->app->bindIf(PeerTransport::class, CurlPeerTransport::class);
    }

    /**
     * The app's settings, with the package's where it has none, at every level. What the app sets stays as it
     * is: a list is never mixed with the package's.
     *
     * @param  array<array-key, mixed>  $own
     * @param  array<array-key, mixed>  $defaults
     * @return array<array-key, mixed>
     */
    private static function fill(array $own, array $defaults): array
    {
        foreach ($defaults as $key => $default) {
            if (! array_key_exists($key, $own)) {
                $own[$key] = $default;
            } elseif (is_array($default) && ! array_is_list($default) && is_array($own[$key]) && ($own[$key] === [] || ! array_is_list($own[$key]))) {
                $own[$key] = self::fill($own[$key], $default);
            }
        }

        return $own;
    }

    public function boot(): void
    {
        // Queued calls (BridgeJob@call): the worker reads tries, timeout, backoff and the expiry
        // from the payload, which takes them from the signed envelope. Once per application boot
        // (a worker boots once); Laravel's test case clears these hooks after every test.
        Queue::createPayloadUsing(static fn ($connection, $queue, array $payload): array => BridgeJob::payloadOptions($payload));

        // Package events the Rust app listens to: always queued (see EventCallbacks).
        $events = (array) $this->app['config']->get('cognate-bridge.callback.events', []);
        if ($events !== []) {
            EventCallbacks::register($this->app, $this->app->make(Dispatcher::class), $events);
        }

        if ($this->app->runningInConsole()) {
            $this->commands([SchemaCommand::class]);
            $this->publishes([
                __DIR__.'/config/cognate-bridge.php' => $this->app->configPath('cognate-bridge.php'),
            ], 'cognate-bridge-config');
        }

        if (! $this->app['config']->get('cognate-bridge.enabled')) {
            return;
        }

        $this->app->singleton(ForwardGuard::class);
        $this->app->make(ForwardGuard::class)->boot();

        $prefix = trim((string) $this->app['config']->get('cognate-bridge.prefix', '_cognate-bridge'), '/');

        if (! $this->app->routesAreCached()) {
            Route::prefix($prefix)
                ->middleware(VerifyBridgeRequest::class)
                ->name('cognate.bridge.')
                ->group(function (): void {
                    Route::get('health', [BridgeController::class, 'health'])->name('health');
                    Route::get('schema', [BridgeController::class, 'schema'])->name('schema');
                    Route::post('call', [BridgeController::class, 'call'])->name('call');
                    Route::post('auth/user', [BridgeController::class, 'authUser'])->name('auth.user');
                    Route::post('session/write', [BridgeController::class, 'sessionWrite'])->name('session.write');
                    Route::post('session/touch', [BridgeController::class, 'sessionTouch'])->name('session.touch');
                    Route::post('context/resolve', [BridgeController::class, 'resolveContext'])->name('context.resolve');
                    Route::post('queue/dispatch', [BridgeController::class, 'dispatch'])->name('queue.dispatch');
                    Route::post('batch', [BridgeController::class, 'batch'])->name('batch');
                    // The PHP -> Rust callbacks live on the Rust side (`/_cognate-bridge/callback/{name}`).
                });
        }

        // A forward the connector routed names its route: PHP's router must match the same one
        // before the route's middleware and handler run (ForwardedRequests::routeMatched).
        $this->app->make(Dispatcher::class)->listen(RouteMatched::class, [ForwardedRequests::class, 'routeMatched']);

        // http_forward: before routing, so the forwarded request is routed by its original path.
        $prepend = static function ($kernel): void {
            if (method_exists($kernel, 'prependMiddleware')) {
                $kernel->prependMiddleware(ForwardedRequests::class);
            }
        };
        if ($this->app->resolved(HttpKernel::class)) {
            $prepend($this->app->make(HttpKernel::class));
        } else {
            $this->app->afterResolving(HttpKernel::class, $prepend);
        }

        // Whatever fails on a bridge path before or around the controller (unknown endpoint,
        // wrong method, maintenance mode, body too large) is answered in the bridge's format,
        // without the message, file or trace that the default handler shows in debug mode.
        $this->callAfterResolving(ExceptionHandler::class, function ($handler) use ($prefix): void {
            if (method_exists($handler, 'renderable')) {
                $handler->renderable(function (Throwable $e, $request) use ($prefix) {
                    if ($request instanceof Request && ($request->is($prefix) || $request->is($prefix.'/*'))) {
                        return Responder::fromThrowable($request, $e);
                    }

                    return null;
                });
            }
        });
    }
}
