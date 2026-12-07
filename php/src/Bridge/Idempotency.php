<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use Closure;
use Illuminate\Contracts\Cache\Repository;

/**
 * `Idempotency-Key` handling for the call endpoint.
 *
 * The first call with a key runs and its outcome (the result, or the application error it threw)
 * is kept for `cognate-bridge.idempotency_ttl` seconds. A repeat with the same key and the same
 * request body gets that outcome back without running the method again; a repeat with a
 * different body is refused (422), and a repeat while the first call is still running gets a
 * retryable 409. Keys are scoped to the service, the method and the call's contexts.
 */
final class Idempotency
{
    public function __construct(
        private readonly Repository $cache,
        private readonly int $ttl,
    ) {
    }

    public static function validKey(string $key): bool
    {
        return (bool) preg_match('/^[A-Za-z0-9_.:-]{1,200}$/', $key);
    }

    /**
     * @param  Closure(): array{0: int, 1: array<string, mixed>}  $run  returns [status, payload]
     * @return array{0: int, 1: array<string, mixed>, 2: bool} [status, payload, replayed]
     */
    public function run(string $service, string $method, string $key, string $body, Closure $run, string $scope = ''): array
    {
        // Scoped to the call's contexts too: two tenants may use the same key.
        $id = 'cognate-bridge:idempotency:'.hash('sha256', $service."\n".$method."\n".$key.($scope === '' || $scope === '[]' ? '' : "\n".$scope));
        $fingerprint = hash('sha256', $body);

        $stored = $this->cache->get($id);
        if (is_array($stored)) {
            return $this->replay($stored, $fingerprint);
        }

        if (! $this->cache->add($id.':running', 1, max(60, $this->ttl))) {
            $stored = $this->cache->get($id);
            if (is_array($stored)) {
                return $this->replay($stored, $fingerprint);
            }
            throw new BridgeException(409, 'idempotency_in_progress', 'A call with this Idempotency-Key is still running; retry later.');
        }

        try {
            [$status, $payload] = $run();
            if ($status === 200 || ($payload['error']['code'] ?? null) === 'application_error') {
                $this->cache->put($id, ['fingerprint' => $fingerprint, 'status' => $status, 'payload' => $payload], $this->ttl);
            }

            return [$status, $payload, false];
        } finally {
            $this->cache->forget($id.':running');
        }
    }

    /**
     * @param  array<string, mixed>  $stored
     * @return array{0: int, 1: array<string, mixed>, 2: bool}
     */
    private function replay(array $stored, string $fingerprint): array
    {
        if (($stored['fingerprint'] ?? null) !== $fingerprint) {
            throw new BridgeException(422, 'idempotency_key_reused', 'This Idempotency-Key was used for a different request.');
        }

        return [(int) $stored['status'], (array) $stored['payload'], true];
    }
}
