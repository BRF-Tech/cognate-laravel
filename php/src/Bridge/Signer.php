<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use InvalidArgumentException;

/**
 * Request and response signatures of the bridge protocol (cognate.bridge/1).
 *
 * The signing key is derived from APP_KEY: HMAC-SHA256 of "cognate-bridge/v1" under the decoded
 * key bytes, so the bridge never uses APP_KEY itself and a signature can't be replayed as any
 * other Laravel MAC. Requests sign the method, the endpoint, a timestamp, a nonce and the body's
 * SHA-256; responses sign the request's nonce, the status and the body's SHA-256, under the key
 * that verified the request. See docs/bridge.md.
 */
final class Signer
{
    public const CONTEXT = 'cognate-bridge/v1';

    public const RESPONSE_CONTEXT = 'cognate-bridge/v1/response';

    public const FORWARD_CONTEXT = 'cognate-bridge/v1/forward';

    public const FORWARD_RESPONSE_CONTEXT = 'cognate-bridge/v1/forward-response';

    /** A call's binary result (a Download): its metadata header and its bytes. */
    public const DOWNLOAD_CONTEXT = 'cognate-bridge/v1/download';

    /** A queued call's envelope, signed by PHP when it pushes the job (BridgeJob@call). */
    public const JOB_CONTEXT = 'cognate-bridge/v1/job';

    /** A PHP -> Rust callback (RustCallback), and the Rust app's answer to it. */
    public const CALLBACK_CONTEXT = 'cognate-bridge/v1/callback';

    public const CALLBACK_RESPONSE_CONTEXT = 'cognate-bridge/v1/callback-response';

    /**
     * The key context of a peer audience (an app that hosts packages for the others, such as a
     * Laravel Go or Laravel Rust app): calls and forwards to it are signed with
     * HMAC-SHA256(APP_KEY bytes, this prefix and the audience), so a key of one audience signs
     * nothing for another, nor for PHP. See docs/bridge-peers.md.
     */
    public const PEER_CONTEXT_PREFIX = 'cognate-bridge/v1/peer/';

    /** The audience of a Laravel Go app. */
    public const AUDIENCE_GO = 'laravel-go';

    /** The audience of a Laravel Rust app. */
    public const AUDIENCE_RUST = 'laravel-rust';

    /**
     * The connector's routing table (docs/connector.md): the context of its key
     * (HMAC-SHA256(APP_KEY bytes, this)) and the first line of what that key signs.
     */
    public const TABLE_CONTEXT = 'cognate-connector/v1/table';

    /**
     * An app's directive to the connector (a reroute, a refused forward), signed with the key
     * that verified the forward and bound to its nonce and the answer's status.
     */
    public const DIRECTIVE_CONTEXT = 'cognate-connector/v1/directive';

    /** An audience: lowercase words of letters and digits joined by `-`, at most 64 bytes. */
    private const AUDIENCE = '/^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/';

    /**
     * The signing key for an APP_KEY value (`base64:...` or the raw key) under a key context: the
     * bridge's own (cognate-bridge/v1) unless another is given.
     */
    public static function deriveKey(string $appKey, string $context = self::CONTEXT): string
    {
        $raw = str_starts_with($appKey, 'base64:')
            ? base64_decode(substr($appKey, 7), true)
            : $appKey;

        if ($raw === false || $raw === '') {
            throw new InvalidArgumentException('The bridge needs APP_KEY to sign requests.');
        }

        return hash_hmac('sha256', $context, $raw, true);
    }

    /**
     * The key context of a peer audience. Audiences are data (a later target adds its own), but
     * each must be a plain name, so no audience's context is a prefix of another's.
     */
    public static function peerContext(string $audience): string
    {
        if (strlen($audience) > 64 || preg_match(self::AUDIENCE, $audience) !== 1) {
            throw new InvalidArgumentException("`{$audience}` isn't a peer audience: lowercase words joined by `-`, such as laravel-go.");
        }

        return self::PEER_CONTEXT_PREFIX.$audience;
    }

    /**
     * The key that signs calls and forwards to a peer of this audience.
     */
    public static function peerKey(string $appKey, string $audience): string
    {
        return self::deriveKey($appKey, self::peerContext($audience));
    }

    /**
     * The signing keys for the current APP_KEY and every APP_PREVIOUS_KEYS entry, current first,
     * under a key context (the bridge's own unless another is given).
     *
     * @param  list<string>  $previousKeys
     * @return list<string>
     */
    public static function keys(string $appKey, array $previousKeys = [], string $context = self::CONTEXT): array
    {
        $keys = [self::deriveKey($appKey, $context)];
        foreach ($previousKeys as $previous) {
            if (is_string($previous) && $previous !== '') {
                $keys[] = self::deriveKey($previous, $context);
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
     * timestamp, the nonce and the SHA-256 of the X-Cognate-Bridge-Forward header's value. The body is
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
     * X-Cognate-Bridge-Download header's value (name, type, length) and the SHA-256 of the bytes.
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
     * The routing table's signature: the context and the table's digest.
     */
    public static function tablePayload(string $digest): string
    {
        return self::TABLE_CONTEXT."\n".$digest;
    }

    /**
     * A directive: the forward's nonce, the answer's status and the SHA-256 of the
     * X-Cognate-Directive header's value.
     */
    public static function directivePayload(string $nonce, int $status, string $header): string
    {
        return implode("\n", [
            self::DIRECTIVE_CONTEXT,
            $nonce,
            (string) $status,
            hash('sha256', $header),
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
