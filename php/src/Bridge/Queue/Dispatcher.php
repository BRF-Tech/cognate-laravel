<?php

declare(strict_types=1);

namespace Cognate\Bridge\Queue;

use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Container\Container;
use Illuminate\Contracts\Queue\Factory as QueueFactory;
use Illuminate\Support\Str;
use Cognate\Bridge\Auth\ActingAs;
use Cognate\Bridge\BridgeException;
use Cognate\Bridge\Context\Contexts;
use Cognate\Bridge\Schema\MethodDefinition;
use Cognate\Bridge\Signer;
use Cognate\Bridge\Values;

/**
 * Pushes a queued call (`POST queue/dispatch`) onto the PHP app's own queue as a
 * `Cognate\Bridge\Queue\BridgeJob@call` job, through the connection's own `push`/`later`: every
 * driver (database, redis, sqs, beanstalkd) and Horizon take it like any job.
 *
 * The Rust app chooses, within `cognate-bridge.queue`'s limits: `queue` (one of `queues`),
 * `delay`, `tries`, `timeout`, `backoff` and `callback` (whether the outcome goes back to the
 * Rust app as a `cognate.job` callback; default true). The envelope's `expires_at` is the delay
 * plus the longest the tries can take, capped at `max_lifetime`; past it the job fails without
 * running.
 */
final class Dispatcher
{
    public function __construct(
        private readonly Container $app,
        private readonly Config $config,
    ) {
    }

    /**
     * The queue options, checked and capped.
     *
     * @param  array<array-key, mixed>  $options
     * @return array{connection: string, queue: string|null, delay: int, tries: int, timeout: int, backoff: list<int>, callback: bool, lifetime: int}
     */
    public function options(array $options): array
    {
        foreach (array_keys($options) as $key) {
            if (! in_array($key, ['queue', 'delay', 'tries', 'timeout', 'backoff', 'callback'], true)) {
                throw new BridgeException(422, 'invalid_job', "`job` has an unknown option `{$key}`.");
            }
        }
        $limits = (array) $this->config->get('cognate-bridge.queue', []);
        $connection = (string) ($limits['connection'] ?? null ?: $this->config->get('queue.default'));
        if ($this->config->get("queue.connections.{$connection}.driver") === 'sync') {
            throw new BridgeException(500, 'bridge_misconfigured', 'Queued calls need an asynchronous queue connection (database, redis, sqs, ...), not `sync`: on `sync` the job would run inside the request and call the Rust app back from it.');
        }
        $queues = array_values(array_filter((array) ($limits['queues'] ?? []), 'is_string'));
        $queue = $options['queue'] ?? null;
        if ($queue !== null && (! is_string($queue) || ! in_array($queue, $queues, true))) {
            throw new BridgeException(422, 'invalid_job', 'The queue is not listed in cognate-bridge.queue.queues.');
        }
        $int = static function (string $name, int $default, int $min, int $max) use ($options): int {
            $value = $options[$name] ?? $default;
            if (! is_int($value)) {
                throw new BridgeException(422, 'invalid_job', "`job.{$name}` must be an integer.");
            }

            return max($min, min($max, $value));
        };
        $delay = $int('delay', 0, 0, (int) ($limits['max_delay'] ?? 86400));
        $tries = $int('tries', (int) ($limits['tries'] ?? 3), 1, max(1, (int) ($limits['max_tries'] ?? 10)));
        $timeout = $int('timeout', (int) ($limits['timeout'] ?? 60), 1, max(1, (int) ($limits['max_timeout'] ?? 600)));
        $backoff = $options['backoff'] ?? ($limits['backoff'] ?? [5, 30, 120]);
        if (! is_array($backoff) || ! array_is_list($backoff) || $backoff === []) {
            throw new BridgeException(422, 'invalid_job', '`job.backoff` must be a list of seconds.');
        }
        $maxBackoff = (int) ($limits['max_backoff'] ?? 3600);
        foreach ($backoff as $index => $seconds) {
            if (! is_int($seconds)) {
                throw new BridgeException(422, 'invalid_job', '`job.backoff` must be a list of seconds.');
            }
            $backoff[$index] = max(0, min($maxBackoff, $seconds));
        }
        $callback = $options['callback'] ?? true;
        if (! is_bool($callback)) {
            throw new BridgeException(422, 'invalid_job', '`job.callback` must be true or false.');
        }

        // The longest the job can live: the delay, every try's timeout and every wait between
        // tries, plus a minute for the worker to pick it up.
        $waits = 0;
        for ($try = 1; $try < $tries; $try++) {
            $waits += $backoff[min($try - 1, count($backoff) - 1)];
        }
        $lifetime = min((int) ($limits['max_lifetime'] ?? 86400), $delay + $tries * $timeout + $waits + 60);

        return [
            'connection' => $connection,
            'queue' => $queue ?? ($limits['queue'] ?? null),
            'delay' => $delay,
            'tries' => $tries,
            'timeout' => $timeout,
            'backoff' => array_values($backoff),
            'callback' => $callback,
            'lifetime' => max(60, $lifetime),
        ];
    }

    /**
     * What the worker would refuse, checked now: the method can be queued, its arguments decode
     * (models exist), the user exists and the contexts can be entered.
     *
     * @param  array<array-key, mixed>  $args
     * @param  array<string, string>  $context
     * @param  array{guard: string, id: int|string}|null  $actingAs
     */
    public function check(MethodDefinition $method, array $args, array $context, ?array $actingAs): void
    {
        if ($method->returns->kind === 'download') {
            throw new BridgeException(422, 'not_queueable', 'A method that returns a Download can\'t be queued: its bytes have nowhere to go.');
        }
        foreach ($method->parameters as $node) {
            if ($node->kind === 'upload') {
                throw new BridgeException(422, 'not_queueable', 'A method that takes an uploaded file can\'t be queued: the file is gone once the request ends.');
            }
        }
        $decode = fn () => $this->app->make(ActingAs::class)->run($actingAs, fn () => Values::arguments($method, $args));
        $context === [] ? $decode() : $this->app->make(Contexts::class)->run($context, $decode);
    }

    /**
     * Pushes the job and returns `{job, connection, queue, expires_at}`.
     *
     * @param  array<array-key, mixed>  $args
     * @param  array<string, string>  $context
     * @param  array{guard: string, id: int|string}|null  $actingAs
     * @param  array{connection: string, queue: string|null, delay: int, tries: int, timeout: int, backoff: list<int>, callback: bool, lifetime: int}  $options
     * @return array{job: string, connection: string, queue: string|null, expires_at: int}
     */
    public function push(string $service, string $method, array $args, array $context, ?array $actingAs, string $idempotencyKey, array $options): array
    {
        $id = (string) Str::uuid();
        $now = time();
        $expiresAt = $now + $options['lifetime'];
        $keys = Signer::keys((string) $this->config->get('app.key', ''), []);
        $data = JobEnvelope::seal([
            'acting_as' => $actingAs,
            'args' => $args === [] ? new \stdClass : $args,
            'backoff' => $options['backoff'],
            'callback' => $options['callback'],
            'context' => $context === [] ? new \stdClass : $context,
            'expires_at' => $expiresAt,
            'id' => $id,
            'idempotency_key' => $idempotencyKey,
            'issued_at' => $now,
            'method' => $method,
            'service' => $service,
            'timeout' => $options['timeout'],
            'tries' => $options['tries'],
        ], $keys[0]);

        $queue = $this->app->make(QueueFactory::class)->connection($options['connection']);
        $job = BridgeJob::class.'@call';
        if ($options['delay'] > 0) {
            $queue->later($options['delay'], $job, $data, $options['queue']);
        } else {
            $queue->push($job, $data, $options['queue']);
        }

        return ['job' => $id, 'connection' => $options['connection'], 'queue' => $options['queue'], 'expires_at' => $expiresAt];
    }
}
