<?php

declare(strict_types=1);

namespace Cognate\Bridge\Queue;

use Illuminate\Contracts\Cache\Factory as CacheFactory;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Contracts\Container\Container;
use Illuminate\Contracts\Queue\Job;
use Illuminate\Support\Str;
use Cognate\Bridge\BridgeException;
use Cognate\Bridge\Callback\CallbackClient;
use Cognate\Bridge\Callback\CallbackFailed;
use Cognate\Bridge\Callback\RustCallback;
use Cognate\Bridge\Http\BridgeController;
use Cognate\Bridge\ServiceRegistry;
use Cognate\Bridge\Signer;
use Throwable;

/**
 * Runs a queued call: `Cognate\Bridge\Queue\BridgeJob@call`, pushed by Dispatcher.
 *
 * 1. The envelope's signature is checked (JobEnvelope); an unsigned or tampered job fails at
 *    once. No nonce is used up, so Laravel's own retries run the same job again.
 * 2. Past `expires_at`, the job fails without running (`expired`).
 * 3. One worker at a time per job ID (a cache lock); another one releases the job and tries later.
 * 4. A call that already completed (the job ran, then the worker died before deleting it, or the
 *    same envelope was pushed twice) isn't run again: its stored outcome is reported instead.
 * 5. The call runs like a synchronous one (BridgeController::runCall): in its contexts, as its
 *    user, resolved again now. A user, a model or a context that is gone fails the job at once;
 *    it never falls back to a guest.
 * 6. When the method throws, the job is retried within its `tries` and `backoff`; the last
 *    failure is a `failed` callback.
 *
 * The outcome goes to the Rust app as the `cognate.job` callback (unless the call asked for none):
 * `{"job", "idempotency_key", "service", "method", "context", "status", "result"|"error",
 * "attempts"}`, `status` being `completed`, `failed` or `expired`. Its callback ID is
 * `job:<id>:<status>`, the same when it is sent again.
 */
final class BridgeJob
{
    public const CALLBACK = 'cognate.job';

    public function __construct(
        private readonly Container $app,
        private readonly Config $config,
    ) {
    }

    /**
     * The queue payload keys Laravel's worker reads for this job, from its envelope: tries,
     * timeout and backoff (Queue::createPayloadUsing). Not `retryUntil`: with it, Laravel's worker
     * ignores the tries and retries until that time; the expiry is checked here instead.
     *
     * @param  array<string, mixed>  $payload
     * @return array<string, mixed>
     */
    public static function payloadOptions(array $payload): array
    {
        if (($payload['job'] ?? null) !== self::class.'@call') {
            return [];
        }
        $envelope = json_decode((string) ($payload['data']['envelope'] ?? ''), true);
        if (! is_array($envelope)) {
            return [];
        }

        return [
            'displayName' => 'cognate:'.($envelope['service'] ?? '?').'.'.($envelope['method'] ?? '?'),
            'maxTries' => (int) ($envelope['tries'] ?? 1),
            'timeout' => (int) ($envelope['timeout'] ?? 60),
            'backoff' => implode(',', array_map('intval', (array) ($envelope['backoff'] ?? [0]))),
            'failOnTimeout' => true,
        ];
    }

    /**
     * @param  array<string, mixed>  $data
     */
    public function call(Job $job, array $data): void
    {
        try {
            $envelope = JobEnvelope::open($data, $this->keys());
        } catch (InvalidJob $e) {
            $job->fail($e);

            return;
        }
        if (time() > $envelope['expires_at']) {
            $job->fail(new InvalidJob('The queued call expired before it could run.', ['code' => 'job_expired', 'message' => 'The queued call expired before it could run.'], 'expired'));

            return;
        }

        $cache = $this->app->make(CacheFactory::class)->store($this->config->get('cognate-bridge.cache_store'));
        $lock = $cache->lock('cognate-bridge:job-lock:'.$envelope['id'], max(30, (int) ($envelope['timeout'] ?? 60) + 30));
        if (! $lock->get()) {
            $job->release(5);

            return;
        }
        try {
            $doneKey = 'cognate-bridge:job-done:'.$envelope['id'];
            $outcome = $cache->get($doneKey);
            if (! is_array($outcome)) {
                $outcome = ['status' => 'completed', 'result' => $this->run($envelope)];
                $ttl = max(60, $envelope['expires_at'] - time() + (int) $this->config->get('cognate-bridge.idempotency_ttl', 600));
                $cache->put($doneKey, $outcome, $ttl);
            }
        } catch (InvalidJob $e) {
            $lock->release();
            $job->fail($e);

            return;
        } catch (Throwable $e) {
            $lock->release();
            throw $e;
        }
        $lock->release();

        $this->report($envelope, $outcome + ['attempts' => $job->attempts()]);
        $job->delete();
    }

    /**
     * The last failure: the Rust app gets a `failed` (or `expired`) callback.
     *
     * @param  array<string, mixed>  $data
     */
    public function failed(array $data, Throwable $e, mixed ...$rest): void
    {
        try {
            $envelope = JobEnvelope::open($data, $this->keys());
        } catch (InvalidJob) {
            // Not this app's job: nothing to tell the Rust app.
            return;
        }
        $job = $rest[1] ?? null;
        $attempts = $job instanceof Job ? $job->attempts() : null;
        [$status, $error] = match (true) {
            $e instanceof InvalidJob => [$e->status, $e->error ?? ['code' => 'job_invalid', 'message' => $e->getMessage()]],
            $e instanceof CallFailed => ['failed', $e->error],
            $e instanceof BridgeException => ['failed', $e->toArray()],
            default => ['failed', $this->hidden($e, $envelope)],
        };
        $this->report($envelope, ['status' => $status, 'error' => $error, 'attempts' => $attempts]);
    }

    /**
     * @param  array<string, mixed>  $envelope
     */
    private function run(array $envelope): mixed
    {
        $method = $this->app->make(ServiceRegistry::class)->method($envelope['service'], $envelope['method']);
        if ($method === null) {
            throw new InvalidJob('The queued method is no longer exposed.', BridgeException::notExposed()->toArray());
        }
        $context = is_array($envelope['context'] ?? null) ? $envelope['context'] : [];
        $actingAs = is_array($envelope['acting_as'] ?? null) ? $envelope['acting_as'] : null;
        try {
            [$status, $payload] = $this->app->make(BridgeController::class)->runCall($method, $envelope['args'], $context, $actingAs);
        } catch (BridgeException $e) {
            // The user, a context or the arguments are gone or wrong: running again doesn't help.
            throw new InvalidJob($e->getMessage(), $e->toArray());
        }
        if ($status === 200 && is_array($payload)) {
            return $payload['result'] ?? null;
        }
        $error = is_array($payload) ? (array) ($payload['error'] ?? []) : [];
        if (($error['code'] ?? null) === 'application_error') {
            throw new CallFailed($error);
        }

        throw new InvalidJob((string) ($error['message'] ?? 'The queued call was refused.'), $error);
    }

    /**
     * Sends the outcome to the Rust app now; when it can't be reached, from the callback queue.
     *
     * @param  array<string, mixed>  $envelope
     * @param  array<string, mixed>  $outcome
     */
    private function report(array $envelope, array $outcome): void
    {
        if (($envelope['callback'] ?? true) !== true) {
            return;
        }
        $data = [
            'job' => $envelope['id'],
            'idempotency_key' => $envelope['idempotency_key'],
            'service' => $envelope['service'],
            'method' => $envelope['method'],
            'context' => is_array($envelope['context'] ?? null) && $envelope['context'] !== [] ? $envelope['context'] : new \stdClass,
        ] + $outcome;
        $id = 'job:'.$envelope['id'].':'.$outcome['status'];
        try {
            $this->app->make(CallbackClient::class)->send(self::CALLBACK, $data, $id);
        } catch (CallbackFailed $e) {
            if ($e->retryable) {
                RustCallback::queue(self::CALLBACK, $data, $id);

                return;
            }
            report($e);
        }
    }

    /**
     * @param  array<string, mixed>  $envelope
     * @return array<string, mixed>
     */
    private function hidden(Throwable $e, array $envelope): array
    {
        $traceId = (string) Str::uuid();
        try {
            $this->app->make('log')->error('cognate bridge job: '.$e::class, ['cognate_trace_id' => $traceId, 'cognate_call' => $envelope['service'].'.'.$envelope['method'], 'exception' => $e]);
        } catch (Throwable) {
        }

        return ['code' => 'job_failed', 'message' => 'The queued call failed; see the PHP log for this trace_id.', 'trace_id' => $traceId];
    }

    /**
     * @return list<string>
     */
    private function keys(): array
    {
        return Signer::keys((string) $this->config->get('app.key', ''), array_values((array) $this->config->get('app.previous_keys', [])));
    }
}
