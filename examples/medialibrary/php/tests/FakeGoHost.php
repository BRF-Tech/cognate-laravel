<?php

namespace Tests;

use Cognate\Bridge\Peer\PeerTransport;
use Cognate\Bridge\Signer;

/**
 * A stand-in for a Go package host (bridge.Host) as a PeerTransport: it checks each call's
 * signature under the laravel-go audience key the way the host does, records the call, and
 * answers what the test queued, signed for the call's nonce unless the test says otherwise.
 */
final class FakeGoHost implements PeerTransport
{
    /** @var list<array{url: string, socket: string|null, headers: array<string, string>, body: array<string, mixed>, signed: bool, php_key: bool}> */
    public array $received = [];

    /** @var list<array{status: int, body: string, sign: string, headers: array<string, string>}> */
    private array $answers = [];

    public function __construct(private readonly string $appKey)
    {
    }

    /**
     * Queues an answer: a JSON payload (or raw text), signed with the laravel-go key unless
     * `$sign` is `none` (unsigned) or `other` (another key's signature).
     *
     * @param  array<string, mixed>|string  $payload
     */
    public function reply(int $status, array|string $payload, string $sign = 'peer'): self
    {
        $this->answers[] = ['status' => $status, 'body' => is_string($payload) ? $payload : json_encode($payload, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES), 'sign' => $sign, 'headers' => []];

        return $this;
    }

    /**
     * Queues an error answer with the bridge's envelope.
     *
     * @param  array<string, mixed>  $extra
     */
    public function fail(int $status, string $code, string $message = 'm', array $extra = []): self
    {
        return $this->reply($status, ['ok' => false, 'error' => $extra + ['code' => $code, 'message' => $message, 'exception' => null, 'exception_chain' => [], 'trace_id' => null, 'details' => null]]);
    }

    /**
     * Queues a download answer: the bytes, their metadata header and the download signature.
     * `$signedBytes` are the bytes the signature covers (the same unless a test tampers).
     */
    public function file(string $bytes, string $name, string $type, ?string $signedBytes = null, ?int $length = null): self
    {
        $meta = rtrim(strtr(base64_encode((string) json_encode(['length' => $length ?? strlen($bytes), 'name' => $name, 'type' => $type])), '+/', '-_'), '=');
        $this->answers[] = ['status' => 200, 'body' => $bytes, 'sign' => 'download', 'headers' => ['x-cognate-bridge-download' => $meta, 'content-type' => 'application/octet-stream'], 'signed_bytes' => $signedBytes ?? $bytes];

        return $this;
    }

    /** Queues a connection failure (status 0). */
    public function unreachable(): self
    {
        $this->answers[] = ['status' => 0, 'body' => '', 'sign' => 'none', 'headers' => []];

        return $this;
    }

    public function post(string $url, ?string $socket, array $headers, string $body, float $timeout): array
    {
        $key = Signer::peerKey($this->appKey, Signer::AUDIENCE_GO);
        $payload = Signer::requestPayload('POST', 'call', $headers['X-Cognate-Bridge-Timestamp'], $headers['X-Cognate-Bridge-Nonce'], $body);
        $this->received[] = [
            'url' => $url,
            'socket' => $socket,
            'headers' => $headers,
            'body' => json_decode($body, true),
            'raw' => $body,
            'timeout' => $timeout,
            'signed' => hash_equals(Signer::sign($key, $payload), $headers['X-Cognate-Bridge-Signature']),
            'php_key' => hash_equals(Signer::sign(Signer::deriveKey($this->appKey), $payload), $headers['X-Cognate-Bridge-Signature']),
        ];
        $answer = array_shift($this->answers) ?? ['status' => 500, 'body' => '{"ok":false,"error":{"code":"internal_error","message":"no answer queued"}}', 'sign' => 'peer', 'headers' => []];
        $nonce = $headers['X-Cognate-Bridge-Nonce'];
        $answerHeaders = $answer['headers'];
        $signing = match ($answer['sign']) {
            'other' => Signer::peerKey($this->appKey, Signer::AUDIENCE_RUST),
            default => $key,
        };
        if ($answer['sign'] === 'download') {
            $answerHeaders['x-cognate-bridge-signature'] = Signer::sign($key, Signer::downloadPayload($nonce, 200, $answerHeaders['x-cognate-bridge-download'], hash('sha256', $answer['signed_bytes'])));
        } elseif ($answer['sign'] !== 'none') {
            $answerHeaders['x-cognate-bridge-signature'] = Signer::sign($signing, Signer::responsePayload($nonce, $answer['status'], $answer['body']));
        }

        return ['status' => $answer['status'], 'headers' => $answerHeaders, 'body' => $answer['body']];
    }
}
