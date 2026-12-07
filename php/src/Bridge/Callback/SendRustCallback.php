<?php

declare(strict_types=1);

namespace Cognate\Bridge\Callback;

use Illuminate\Bus\Queueable;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Bus\Dispatchable;
use Illuminate\Queue\InteractsWithQueue;

/**
 * A callback to the Rust app, sent from a queue worker (RustCallback::queue). Retried while the
 * Rust app is unreachable or answers 5xx; failed at once when it refuses the callback.
 */
final class SendRustCallback implements ShouldQueue
{
    use Dispatchable;
    use InteractsWithQueue;
    use Queueable;

    public int $tries;

    /** @var list<int> */
    public array $backoff;

    /**
     * @param  mixed  $data  plain data: scalars, arrays, null
     */
    public function __construct(
        public readonly string $name,
        public readonly mixed $data,
        public readonly string $id,
    ) {
        $this->tries = max(1, (int) config('cognate-bridge.callback.tries', 8));
        $this->backoff = array_values(array_map('intval', (array) config('cognate-bridge.callback.backoff', [1, 5, 15, 60, 300])));
    }

    public function handle(CallbackClient $client): void
    {
        try {
            $client->send($this->name, $this->data, $this->id);
        } catch (CallbackFailed $e) {
            if (! $e->retryable && $this->job !== null) {
                $this->fail($e);

                return;
            }
            throw $e;
        }
    }
}
