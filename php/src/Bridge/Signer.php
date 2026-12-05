<?php

declare(strict_types=1);

namespace Phrust\Bridge;

use InvalidArgumentException;

/**
 * Request and response signatures of the bridge protocol (phrust.bridge/1).
 *
 * The signing key is derived from APP_KEY: HMAC-SHA256 of "phrust-bridge/v1" under the decoded
 * key bytes, so the bridge never uses APP_KEY itself and a signature can't be replayed as any
 * other Laravel MAC. Requests sign the method, the endpoint, a timestamp, a nonce and the body's
 * SHA-256; responses sign the request's nonce, the status and the body's SHA-256, under the key
 * that verified the request. See docs/bridge.md.
 */
final class Signer
{
    public const CONTEXT = 'phrust-bridge/v1';

    public const RESPONSE_CONTEXT = 'phrust-bridge/v1/response';

    public const FORWARD_CONTEXT = 'phrust-bridge/v1/forward';

    public const FORWARD_RESPONSE_CONTEXT = 'phrust-bridge/v1/forward-response';

    /** A call's binary result (a Download): its metadata header and its bytes. */
    public const DOWNLOAD_CONTEXT = 'phrust-bridge/v1/download';

    /** A queued call's envelope, signed by PHP when it pushes the job (BridgeJob@call). */
    public const JOB_CONTEXT = 'phrust-bridge/v1/job';

    /** A PHP -> Rust callback (RustCallback), and the Rust app's answer to it. */
    public const CALLBACK_CONTEXT = 'phrust-bridge/v1/callback';

    public const CALLBACK_RESPONSE_CONTEXT = 'phrust-bridge/v1/callback-response';

    /**
     * The signing key for an APP_KEY value: `base64:...` or the raw key.
     */
    public static function deriveKey(string $appKey): string
    {
        $raw = str_starts_with($appKey, 'base64:')
            ? base64_decode(substr($appKey, 7), true)
            : $appKey;

        if ($raw === false || $raw === '') {
            throw new InvalidArgumentException('The bridge needs APP_KEY to sign requests.');
        }

        return hash_hmac('sha256', self::CONTEXT, $raw, true);
    }

    /**
     * The signing keys for the current APP_KEY and every APP_PREVIOUS_KEYS entry, current first.
     *
     * @param  list<string>  $previousKeys
     * @return list<string>
     */
    public static function keys(string $appKey, array $previousKeys = []): array
    {
        $keys = [self::deriveKey($appKey)];
        foreach ($previousKeys as $previous) {
            if (is_string($previous) && $previous !== '') {
                $keys[] = self::deriveKey($previous);
            }
        }

        return $keys;
    }

    public static function requestPayload(string $method, string $endpoint, string $timestamp, string $nonce, string $body): string
    {
        return implode("\n", [
            self::CONTEXT,
            strtoupper($method),
            $endpoint,
            $timestamp,
            $nonce,
            hash('sha256', $body),
        ]);
    }

    public static function responsePayload(string $nonce, int $status, string $body): string
    {
        return implode("\n", [
            self::RESPONSE_CONTEXT,
            $nonce,
            (string) $status,
            hash('sha256', $body),
        ]);
    }

    /**
     * A forwarded request (http_forward): the method, the original target (path and query), the
     * timestamp, the nonce and the SHA-256 of the X-Phrust-Forward header's value. The body is
     * streamed, so it isn't signed; its length is in the envelope.
     */
    public static function forwardPayload(string $method, string $target, string $timestamp, string $nonce, string $envelope): string
    {
        return implode("\n", [
            self::FORWARD_CONTEXT,
            strtoupper($method),
            $target,
            $timestamp,
            $nonce,
            hash('sha256', $envelope),
        ]);
    }

    public static function forwardResponsePayload(string $nonce, int $status): string
    {
        return implode("\n", [
            self::FORWARD_RESPONSE_CONTEXT,
            $nonce,
            (string) $status,
        ]);
    }

    /**
     * A call's binary result: the request's nonce, the status, the SHA-256 of the
     * X-Phrust-Download header's value (name, type, length) and the SHA-256 of the bytes.
     */
    public static function downloadPayload(string $nonce, int $status, string $meta, string $bodyHash): string
    {
        return implode("\n", [
            self::DOWNLOAD_CONTEXT,
            $nonce,
            (string) $status,
            hash('sha256', $meta),
            $bodyHash,
        ]);
    }

    /**
     * A queued call's envelope: the exact JSON text the job carries.
     */
    public static function jobPayload(string $envelope): string
    {
        return implode("\n", [
            self::JOB_CONTEXT,
            hash('sha256', $envelope),
        ]);
    }

    /**
     * A callback to the Rust app: like a request, under its own context, with the callback's
     * name in place of the endpoint (`callback/<name>`).
     */
    public static function callbackPayload(string $endpoint, string $timestamp, string $nonce, string $body): string
    {
        return implode("\n", [
            self::CALLBACK_CONTEXT,
            'POST',
            $endpoint,
            $timestamp,
            $nonce,
            hash('sha256', $body),
        ]);
    }

    public static function callbackResponsePayload(string $nonce, int $status, string $body): string
    {
        return implode("\n", [
            self::CALLBACK_RESPONSE_CONTEXT,
            $nonce,
            (string) $status,
            hash('sha256', $body),
        ]);
    }

    /**
     * Lowercase hex HMAC-SHA256.
     */
    public static function sign(string $key, string $payload): string
    {
        return hash_hmac('sha256', $payload, $key);
    }

    /**
     * Whether `$signature` matches `$payload` under one of `$keys`; returns the matching key.
     *
     * @param  list<string>  $keys
     */
    public static function verify(array $keys, string $payload, string $signature): ?string
    {
        $match = null;
        foreach ($keys as $key) {
            // Compare against every key, so the time taken doesn't tell which one matched.
            if (hash_equals(self::sign($key, $payload), $signature) && $match === null) {
                $match = $key;
            }
        }

        return $match;
    }
}
