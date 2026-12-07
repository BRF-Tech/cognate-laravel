<?php

declare(strict_types=1);

namespace Cognate\Bridge\Callback;

use Illuminate\Support\Str;

/**
 * Calls the Rust app back: `RustCallback::send('media.converted', [...])` now, or
 * `RustCallback::queue(...)` from a queue worker. The Rust app accepts only the names it
 * registered (`cognate::Callbacks::on`), signed under the callback context, from an allowed
 * transport (see docs/bridge.md, "Signed PHP -> Rust callbacks").
 *
 *     RustCallback::queue('invoice.paid', ['invoice' => ['type' => 'invoice', 'id' => $invoice->id]]);
 *
 * `send()` is refused (ReentryRefused) while PHP handles a request from the Rust app, because the
 * Rust app is waiting for it; `queue()` always works. Each callback carries an `id` that stays
 * the same when it is sent again, so the Rust handler can drop repeats.
 */
final class RustCallback
{
    /**
     * Sends the callback now and returns the Rust handler's result.
     */
    public static function send(string $name, mixed $data = null, ?string $id = null): mixed
    {
        return app(CallbackClient::class)->send($name, $data, $id ?? (string) Str::uuid());
    }

    /**
     * Sends the callback from a queue worker, with retries (`cognate-bridge.callback.tries`,
     * `backoff`), and returns its ID. On a `sync` connection it is sent once the response has gone
     * out, outside the request that queued it.
     */
    public static function queue(string $name, mixed $data = null, ?string $id = null): string
    {
        if (! CallbackClient::validName($name)) {
            throw new \InvalidArgumentException("`{$name}` isn't a callback name: lowercase words joined by `.` or `-`.");
        }
        $id ??= (string) Str::uuid();
        $job = new SendRustCallback($name, $data, $id);
        $connection = config('cognate-bridge.callback.connection') ?? config('queue.default');
        if (config("queue.connections.{$connection}.driver") === 'sync') {
            app()->terminating(static function () use ($job): void {
                try {
                    $job->handle(app(CallbackClient::class));
                } catch (\Throwable $e) {
                    report($e);
                }
            });

            return $id;
        }
        dispatch($job->onConnection($connection)->onQueue(config('cognate-bridge.callback.queue')));

        return $id;
    }
}
