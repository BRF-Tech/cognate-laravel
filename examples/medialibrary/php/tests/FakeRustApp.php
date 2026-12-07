<?php

namespace Tests;

use Cognate\Bridge\Callback\CallbackTransport;
use Cognate\Bridge\Signer;

/**
 * A stand-in for the Rust app's callback route, as a CallbackTransport: it checks each callback's
 * signature the way `cognate::callback_routes` does, records it, and answers signed (or as the
 * test says).
 */
final class FakeRustApp implements CallbackTransport
{
    /** @var list<array{url: string, socket: string|null, headers: array<string, string>, body: array<string, mixed>, signed: bool}> */
    public array $received = [];

    /** The status to answer with; 0 = unreachable. */
    public int $status = 200;

    public bool $signAnswers = true;

    public function __construct(private readonly string $appKey)
    {
    }

    public function post(string $url, ?string $socket, array $headers, string $body, float $timeout): array
    {
        $name = substr($url, strrpos($url, '/callback/') + strlen('/callback/'));
        $key = Signer::deriveKey($this->appKey);
        $signed = hash_equals(
            Signer::sign($key, Signer::callbackPayload('callback/'.$name, $headers['X-Cognate-Bridge-Timestamp'], $headers['X-Cognate-Bridge-Nonce'], $body)),
            $headers['X-Cognate-Bridge-Signature'],
        );
        $this->received[] = ['url' => $url, 'socket' => $socket, 'headers' => $headers, 'body' => json_decode($body, true), 'signed' => $signed];
        if ($this->status === 0) {
            return ['status' => 0, 'signature' => null, 'body' => ''];
        }
        $answer = $this->status < 300 ? '{"ok":true,"result":{"seen":true}}' : '{"ok":false,"error":{"code":"handler_failed"}}';

        return [
            'status' => $this->status,
            'signature' => $this->signAnswers ? Signer::sign($key, Signer::callbackResponsePayload($headers['X-Cognate-Bridge-Nonce'], $this->status, $answer)) : null,
            'body' => $answer,
        ];
    }

    /**
     * @return list<array<string, mixed>> the bodies received for this callback name
     */
    public function bodies(string $name): array
    {
        $bodies = [];
        foreach ($this->received as $request) {
            if (($request['body']['name'] ?? null) === $name) {
                $bodies[] = $request['body'];
            }
        }

        return $bodies;
    }
}
