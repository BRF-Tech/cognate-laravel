<?php

declare(strict_types=1);

namespace Cognate\Bridge\Peer;

use Illuminate\Auth\Access\AuthorizationException;
use Illuminate\Auth\AuthenticationException;
use Illuminate\Contracts\Auth\Factory as AuthFactory;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Database\DatabaseManager;
use Illuminate\Database\Eloquent\ModelNotFoundException;
use Illuminate\Validation\ValidationException;
use JsonException;
use Cognate\Bridge\AuthUserResolver;
use Cognate\Bridge\Download;
use Cognate\Bridge\Responder;
use Cognate\Bridge\Signer;
use Cognate\Bridge\Transport\Destination;
use Cognate\Bridge\Transport\InvalidDestination;
use stdClass;
use Symfony\Component\HttpKernel\Exception\HttpException;

/**
 * Calls a package another app hosts (docs/bridge-peers.md): a Go package in a Laravel Go app's
 * bridge.Host, from PHP code, through the stubs `cargo cognate bridge generate --lang php` writes.
 *
 * Configured per host in `cognate-bridge.peers` (`'go' => ['url' => ..., 'audience' =>
 * 'laravel-go']`); the URL follows CallbackClient's rules (a Unix socket, plain HTTP to loopback
 * only, HTTPS elsewhere, no redirects). Every call is signed with the host's audience key
 * (Signer::peerKey) and carries a signed scope: its deadline (the smaller of its budget and what
 * is left of the call PHP is serving) and the chain of apps waiting on it, PHP last. The answer
 * must be signed for the call's nonce.
 *
 * What it refuses before sending: a call to an app already in the chain (PeerLoop, 508), a call
 * that touches the host's database inside an open transaction (TransactionOpen), a call that
 * needs a user without one (AuthenticationException) or a tenant outside one.
 *
 * The host's answers become PHP's own exceptions: validation_failed a ValidationException,
 * http_error an HttpException with its status, model_not_found, forbidden and unauthenticated
 * Laravel's, application_error a PeerCallFailed (500) carrying the host's class chain; no usable
 * answer (unreachable, timed out, unsigned, deadline_exceeded, schema_mismatch) is
 * PeerUnavailable (502).
 */
final class PeerClient
{
    public function __construct(
        private readonly Config $config,
        private readonly PeerTransport $transport,
        private readonly AuthFactory $auth,
        private readonly DatabaseManager $db,
    ) {
    }

    /**
     * Calls `$service.$method` on the host `$host` and returns its result.
     *
     * @param  array<string, mixed>  $args
     */
    public function call(string $host, string $service, string $method, array $args, PeerOptions $options): mixed
    {
        $answer = $this->exchange($host, $service, $method, $args, $options);
        if ($answer['status'] < 200 || $answer['status'] >= 300) {
            throw $this->failure($answer, $host, $service, $method);
        }
        if (! $this->signedResponse($answer)) {
            throw new PeerUnavailable("The answer of {$service}.{$method} isn't signed by the host.");
        }
        try {
            $decoded = json_decode($answer['body'], true, 512, JSON_THROW_ON_ERROR | JSON_BIGINT_AS_STRING);
        } catch (JsonException) {
            throw new PeerUnavailable("The answer of {$service}.{$method} isn't JSON.");
        }
        if (! is_array($decoded) || ($decoded['ok'] ?? null) !== true || ! array_key_exists('result', $decoded)) {
            throw new PeerUnavailable("The answer of {$service}.{$method} isn't the bridge's.");
        }

        return $decoded['result'];
    }

    /**
     * Calls a method whose result is a file, and returns it once its bytes match the host's
     * signature. The bytes are held in memory (at most the host's answer).
     *
     * @param  array<string, mixed>  $args
     */
    public function download(string $host, string $service, string $method, array $args, PeerOptions $options): Download
    {
        if ($options->idempotencyKey !== null) {
            throw new \InvalidArgumentException('A call whose result is a Download can\'t carry an Idempotency-Key.');
        }
        $answer = $this->exchange($host, $service, $method, $args, $options);
        $meta = $answer['headers']['x-cognate-bridge-download'] ?? null;
        if ($answer['status'] !== 200 || $meta === null) {
            throw $this->failure($answer, $host, $service, $method);
        }
        $signature = strtolower($answer['headers']['x-cognate-bridge-signature'] ?? '');
        $payload = Signer::downloadPayload($answer['nonce'], 200, $meta, hash('sha256', $answer['body']));
        if (Signer::verify([$answer['key']], $payload, $signature) === null) {
            throw new PeerUnavailable("The file of {$service}.{$method} isn't the one the host signed.");
        }
        $decoded = base64_decode(strtr($meta, '-_', '+/'), true);
        $fields = is_string($decoded) ? json_decode($decoded, true) : null;
        if (! is_array($fields) || ($fields['length'] ?? null) !== strlen($answer['body'])) {
            throw new PeerUnavailable("The file of {$service}.{$method} isn't as long as the host signed.");
        }
        $name = is_string($fields['name'] ?? null) ? $fields['name'] : null;
        $type = is_string($fields['type'] ?? null) ? $fields['type'] : null;

        return Download::of($answer['body'], $name, $type);
    }

    /**
     * Sends the call, repeating it after a transient failure when it may be repeated, each time
     * with a new nonce and signature.
     *
     * @param  array<string, mixed>  $args
     * @return array{status: int, headers: array<string, string>, body: string, nonce: string, key: string}
     */
    private function exchange(string $host, string $service, string $method, array $args, PeerOptions $options): array
    {
        $peer = (array) $this->config->get("cognate-bridge.peers.{$host}", []);
        $url = trim((string) ($peer['url'] ?? ''));
        if ($url === '') {
            throw new PeerUnavailable("cognate-bridge.peers.{$host}.url is not set.");
        }
        $audience = (string) ($peer['audience'] ?? '');
        $prefix = trim((string) ($peer['prefix'] ?? '_cognate-bridge'), '/');
        try {
            [$target, $socket] = Destination::resolve($url, '/'.$prefix.'/call', "cognate-bridge.peers.{$host}.url");
        } catch (InvalidDestination $e) {
            throw new PeerUnavailable($e->getMessage());
        }
        $key = Signer::peerKey((string) $this->config->get('app.key', ''), $audience);

        $call = "{$service}.{$method}";
        $scope = Scope::current();
        $chain = $scope['chain'] ?? [Scope::NAME];
        if (in_array($host, $chain, true)) {
            throw new PeerLoop($host, $chain);
        }
        if ($options->db !== 'none' && $this->inTransaction()) {
            throw new TransactionOpen($call);
        }

        // The host's deadline comes a margin before this client gives up (a tenth of the budget,
        // at most 250 ms), so the host stops first and its deadline_exceeded reaches PHP.
        $budgetMs = $options->timeoutMs ?? (int) round(max(0.001, (float) ($peer['timeout'] ?? 10)) * 1000);
        $marginMs = min(intdiv($budgetMs, 10), 250);
        $deadline = Scope::nowMs() + $budgetMs - $marginMs;
        if (($scope['deadline'] ?? null) !== null) {
            $deadline = min($deadline, $scope['deadline']);
        }
        $body = Responder::encode($this->body($service, $method, $args, $options, $call) + [
            'scope' => ['deadline' => $deadline, 'chain' => $chain],
        ]);

        $headers = ['Content-Type' => 'application/json', 'Accept' => 'application/json'];
        if ($options->schema !== null) {
            $headers['X-Cognate-Bridge-Schema'] = $options->schema;
        }
        if ($options->idempotencyKey !== null) {
            $headers['Idempotency-Key'] = $options->idempotencyKey;
        }
        $attempts = $options->retryable() ? 1 + max(0, (int) ($peer['retries'] ?? 2)) : 1;
        for ($attempt = 1; ; $attempt++) {
            $left = $deadline - Scope::nowMs();
            if ($left <= 0) {
                throw new PeerUnavailable("{$call} didn't answer before its deadline.", true);
            }
            $timestamp = (string) time();
            $nonce = bin2hex(random_bytes(16));
            $signed = $headers + [
                'X-Cognate-Bridge-Timestamp' => $timestamp,
                'X-Cognate-Bridge-Nonce' => $nonce,
                'X-Cognate-Bridge-Signature' => Signer::sign($key, Signer::requestPayload('POST', 'call', $timestamp, $nonce, $body)),
            ];
            $answer = $this->transport->post($target, $socket, $signed, $body, ($left + $marginMs) / 1000);
            $transient = $answer['status'] === 0 || $answer['status'] === 503;
            if (! $transient || $attempt >= $attempts) {
                return $answer + ['nonce' => $nonce, 'key' => $key];
            }
            usleep(min(1_000_000, 50_000 << min($attempt, 5)));
        }
    }

    /**
     * The call's body: `{service, method, args, acting_as?, tenant?}`.
     *
     * @param  array<string, mixed>  $args
     * @return array<string, mixed>
     */
    private function body(string $service, string $method, array $args, PeerOptions $options, string $call): array
    {
        $body = ['service' => $service, 'method' => $method, 'args' => $args === [] ? new stdClass : $args];

        if ($options->actingAs !== 'none') {
            $guard = $options->guard ?? (string) $this->config->get('auth.defaults.guard', 'web');
            $user = $options->user ?? $this->auth->guard($guard)->user();
            if ($user === null && $options->actingAs === 'required') {
                throw new AuthenticationException("{$call} needs a user.");
            }
            if ($user !== null) {
                $attributes = AuthUserResolver::attributesOf($user, (array) $this->config->get('cognate-bridge.auth.attributes', ['name', 'email']));
                $body['acting_as'] = [
                    'guard' => $guard,
                    'id' => $user->getAuthIdentifier(),
                    'attributes' => $attributes === [] ? new stdClass : $attributes,
                ];
            }
        }

        if ($options->needsTenant) {
            $tenant = $options->tenant;
            $data = $options->tenantData;
            if ($tenant === null && function_exists('tenant')) {
                $current = \tenant();
                if (is_object($current) && method_exists($current, 'getTenantKey')) {
                    $tenant = (string) $current->getTenantKey();
                }
            }
            if ($tenant === null || $tenant === '') {
                throw new PeerCallFailed("{$call} runs in the caller's tenant: call it inside one.", 'invalid_context');
            }
            $body['tenant'] = $data === [] ? ['id' => $tenant] : ['id' => $tenant, 'data' => $data];
        }

        return $body;
    }

    private function inTransaction(): bool
    {
        foreach ($this->db->getConnections() as $connection) {
            if ($connection->transactionLevel() > 0) {
                return true;
            }
        }

        return false;
    }

    /**
     * @param  array{status: int, headers: array<string, string>, body: string, nonce: string, key: string}  $answer
     */
    private function signedResponse(array $answer): bool
    {
        $signature = $answer['headers']['x-cognate-bridge-signature'] ?? null;

        return is_string($signature)
            && Signer::verify([$answer['key']], Signer::responsePayload($answer['nonce'], $answer['status'], $answer['body']), strtolower($signature)) !== null;
    }

    /**
     * The exception of an error answer: PHP's own for the codes that have one, PeerCallFailed
     * for the host's uncaught error, PeerUnavailable when there is no usable answer.
     *
     * @param  array{status: int, headers: array<string, string>, body: string, nonce: string, key: string}  $answer
     */
    private function failure(array $answer, string $host, string $service, string $method): \Throwable
    {
        $call = "{$service}.{$method}";
        if ($answer['status'] === 0) {
            return new PeerUnavailable("The host of {$call} couldn't be reached or didn't answer in time.", true);
        }
        if (! $this->signedResponse($answer)) {
            return new PeerUnavailable("The host of {$call} answered {$answer['status']} without its signature.");
        }
        $decoded = json_decode($answer['body'], true);
        $error = is_array($decoded) ? ($decoded['error'] ?? null) : null;
        if (! is_array($error) || ! is_string($error['code'] ?? null)) {
            return new PeerUnavailable("The host of {$call} answered {$answer['status']} without the bridge's error.");
        }
        $code = $error['code'];
        $message = is_string($error['message'] ?? null) ? $error['message'] : '';
        $status = $answer['status'];

        return match ($code) {
            'validation_failed' => ValidationException::withMessages(self::messages($error['details']['errors'] ?? [])),
            'http_error' => new HttpException($status >= 400 && $status < 600 ? $status : 500, $message),
            'model_not_found' => new ModelNotFoundException($message),
            'forbidden' => new AuthorizationException($message),
            'unauthenticated' => new AuthenticationException($message),
            'peer_loop' => new PeerLoop($host, []),
            'deadline_exceeded', 'schema_mismatch', 'unavailable' => new PeerUnavailable("The host of {$call} answered {$status} {$code}.", $code !== 'schema_mismatch'),
            default => new PeerCallFailed(
                $code === 'application_error' ? $message : "The host refused {$call}: {$code}.",
                $code,
                is_string($error['exception'] ?? null) ? $error['exception'] : null,
                array_values(array_filter((array) ($error['exception_chain'] ?? []), 'is_string')),
                is_string($error['trace_id'] ?? null) ? $error['trace_id'] : null,
                $status,
            ),
        };
    }

    /**
     * A validation answer's messages, by field, as ValidationException::withMessages takes them.
     *
     * @return array<string, list<string>>
     */
    private static function messages(mixed $errors): array
    {
        $messages = [];
        if (is_array($errors)) {
            foreach ($errors as $field => $list) {
                if (is_string($field) && is_array($list)) {
                    $messages[$field] = array_values(array_filter($list, 'is_string'));
                }
            }
        }

        return $messages;
    }
}
