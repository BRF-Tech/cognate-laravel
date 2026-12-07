<?php

namespace App\Bridge;

use Illuminate\Support\Facades\Cache;
use Cognate\Bridge\Expose;
use RuntimeException;

/**
 * Methods the example's tests call to exercise the bridge itself: an exception whose message
 * holds a path (it must not reach Rust), a counter for Idempotency-Key replays, a slow call for
 * timeouts, and a round trip through every kind of type the schema supports.
 */
#[Expose('diagnostics')]
final class DiagnosticsService
{
    /**
     * Echo a message back.
     */
    #[Expose(idempotent: true)]
    public function ping(string $message): string
    {
        return $message;
    }

    /**
     * Echo every message back: what a batched call of `ping` would do, for the batching
     * measurement (bridge_bench --batch).
     *
     * @param  list<string>  $messages
     * @return list<string>
     */
    #[Expose(idempotent: true)]
    public function pingMany(array $messages): array
    {
        $answers = [];
        foreach ($messages as $message) {
            $answers[] = $this->ping($message);
        }

        return $answers;
    }

    /**
     * Answers with an HTTP error, as `abort()` does in a controller.
     */
    #[Expose]
    public function refuse(int $status): void
    {
        abort($status, 'Refused by the method.');
    }

    /**
     * Throws an exception whose message contains a file path.
     */
    #[Expose]
    public function fail(): void
    {
        throw new RuntimeException('Could not open '.base_path('.env').' for reading');
    }

    /**
     * Add one to a named counter and return the new value.
     */
    #[Expose]
    public function increment(string $name): int
    {
        $key = 'example-counter:'.$name;
        Cache::store('file')->add($key, 0);

        return (int) Cache::store('file')->increment($key);
    }

    /**
     * Sleep for some milliseconds, then return them.
     */
    #[Expose(idempotent: true)]
    public function sleep(int $milliseconds): int
    {
        usleep(max(0, min($milliseconds, 10_000)) * 1000);

        return $milliseconds;
    }

    /**
     * Return the sample unchanged: a round trip through enums, lists, maps, dates and nulls.
     */
    #[Expose(idempotent: true)]
    public function echo(Sample $sample): Sample
    {
        return $sample;
    }
}
