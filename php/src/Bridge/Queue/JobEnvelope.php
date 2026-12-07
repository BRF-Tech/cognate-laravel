<?php

declare(strict_types=1);

namespace Cognate\Bridge\Queue;

use Cognate\Bridge\Responder;
use Cognate\Bridge\Signer;

/**
 * A queued call, as the job carries it: `{"envelope": "<JSON text>", "signature": "<hex>"}`.
 * The PHP app signs the envelope when it pushes the job (Signer::jobPayload, context
 * `cognate-bridge/v1/job`) and the worker checks the signature before it runs anything, so a
 * row or a list entry written into the queue's storage by anyone without APP_KEY never becomes
 * a bridge call. The envelope has no nonce and no 30-second window: a job may wait for hours
 * (delay, backoff, retries). Its own `expires_at` bounds it instead, and the job ID and the
 * Idempotency-Key stop it from running twice.
 *
 * Envelope keys (sorted): `acting_as` ({guard, id} or null), `args`, `callback` (send the
 * outcome to the Rust app), `context`, `expires_at`, `id`, `idempotency_key`, `issued_at`,
 * `method`, `service`, `timeout`, `tries`, `backoff`.
 */
final class JobEnvelope
{
    /**
     * @param  array<string, mixed>  $envelope
     * @return array{envelope: string, signature: string}
     */
    public static function seal(array $envelope, string $key): array
    {
        ksort($envelope, SORT_STRING);
        $json = Responder::encode($envelope);

        return ['envelope' => $json, 'signature' => Signer::sign($key, Signer::jobPayload($json))];
    }

    /**
     * The envelope of a job's data, when its signature holds under one of `$keys`.
     *
     * @param  list<string>  $keys
     * @return array<string, mixed>
     *
     * @throws InvalidJob
     */
    public static function open(mixed $data, array $keys): array
    {
        $json = is_array($data) ? ($data['envelope'] ?? null) : null;
        $signature = is_array($data) ? ($data['signature'] ?? null) : null;
        if (! is_string($json) || ! is_string($signature) || ! preg_match('/^[0-9a-f]{64}$/', $signature)) {
            throw new InvalidJob('The job carries no signed bridge envelope.');
        }
        if (Signer::verify($keys, Signer::jobPayload($json), $signature) === null) {
            throw new InvalidJob('The job\'s envelope is not signed by this app (APP_KEY).');
        }
        $envelope = json_decode($json, true, 64, JSON_BIGINT_AS_STRING);
        if (! is_array($envelope)
            || ! is_string($envelope['id'] ?? null)
            || ! is_string($envelope['service'] ?? null)
            || ! is_string($envelope['method'] ?? null)
            || ! is_array($envelope['args'] ?? null)
            || ! is_int($envelope['expires_at'] ?? null)
            || ! is_string($envelope['idempotency_key'] ?? null)) {
            throw new InvalidJob('The job\'s envelope is incomplete.');
        }

        return $envelope;
    }
}
