<?php

declare(strict_types=1);

namespace Cognate\Bridge\Http;

use Illuminate\Cache\ArrayStore;
use Illuminate\Cache\NullStore;
use Illuminate\Contracts\Cache\Factory as CacheFactory;
use Illuminate\Contracts\Config\Repository as Config;
use Illuminate\Http\Request;
use Cognate\Bridge\BridgeException;
use Cognate\Bridge\Signer;
use Symfony\Component\HttpFoundation\IpUtils;

/**
 * The checks every bridge request goes through, calls and forwarded requests alike: unsigned
 * requests look like a missing route, then the transport, then the signature's freshness, then
 * its value, then the nonce. See VerifyBridgeRequest and ForwardedRequests.
 */
final class Guard
{
    public const FORWARDING_HEADERS = ['X-Forwarded-For', 'X-Forwarded-Host', 'X-Forwarded-Proto', 'X-Forwarded-Port', 'X-Forwarded-Prefix', 'Forwarded', 'X-Real-IP', 'X-Client-IP', 'True-Client-IP', 'CF-Connecting-IP'];

    private const LOOPBACK = ['127.0.0.0/8', '::1/128', '::ffff:127.0.0.0/104'];

    public function __construct(
        private readonly Config $config,
        private readonly CacheFactory $cache,
    ) {
    }

    /**
     * A request without any of the three signature headers is answered like a path the app
     * doesn't have, so the bridge doesn't show itself to anyone without the key.
     */
    public function requireSigned(Request $request): void
    {
        foreach (['X-Cognate-Bridge-Timestamp', 'X-Cognate-Bridge-Nonce', 'X-Cognate-Bridge-Signature'] as $header) {
            if ($request->headers->has($header)) {
                return;
            }
        }

        throw new BridgeException(404, 'not_found', 'The bridge has no such endpoint.');
    }

    /**
     * Only Unix-socket peers, loopback and the CIDRs in `cognate-bridge.allow`, read from the raw
     * REMOTE_ADDR, and never a request that came through a proxy.
     */
    public function checkTransport(Request $request): void
    {
        foreach (self::FORWARDING_HEADERS as $header) {
            if ($request->headers->has($header)) {
                throw BridgeException::forbidden('transport_not_allowed', 'The bridge does not accept proxied requests.');
            }
        }

        $remote = (string) $request->server->get('REMOTE_ADDR', '');
        $allow = (array) $this->config->get('cognate-bridge.allow', ['unix', 'loopback']);
        $cidrs = [];
        foreach ($allow as $entry) {
            $entry = (string) $entry;
            if ($entry === 'unix' && self::isUnixPeer($remote)) {
                return;
            }
            if ($entry === 'loopback') {
                $cidrs = array_merge($cidrs, self::LOOPBACK);
            } elseif ($entry !== 'unix') {
                $cidrs[] = $entry;
            }
        }

        if ($remote !== '' && filter_var($remote, FILTER_VALIDATE_IP) !== false && IpUtils::checkIp($remote, $cidrs)) {
            return;
        }

        throw BridgeException::forbidden('transport_not_allowed', 'The bridge only accepts requests over a Unix socket or from an allowed address.');
    }

    /**
     * A peer on a Unix socket has no IP address: servers report it as an empty REMOTE_ADDR, "@",
     * or a "unix:" / path value, depending on the SAPI.
     */
    public static function isUnixPeer(string $remote): bool
    {
        return $remote === '' || $remote === '@' || str_starts_with($remote, 'unix:') || str_starts_with($remote, '/');
    }

    /**
     * Checks the signature headers against the payload `$payload` builds from the timestamp and
     * the nonce, and that the nonce is new. Returns [nonce, key that verified].
     *
     * @param  \Closure(string, string): string  $payload  (timestamp, nonce) => signed text
     * @return array{0: string, 1: string}
     */
    public function verify(Request $request, \Closure $payload): array
    {
        $timestamp = (string) $request->headers->get('X-Cognate-Bridge-Timestamp', '');
        $nonce = (string) $request->headers->get('X-Cognate-Bridge-Nonce', '');
        $signature = strtolower((string) $request->headers->get('X-Cognate-Bridge-Signature', ''));

        if ($timestamp === '' || $nonce === '' || $signature === '') {
            throw BridgeException::unauthorized('signature_missing', 'The request is not signed.');
        }
        if (! preg_match('/^\d{1,12}$/', $timestamp) || ! preg_match('/^[A-Za-z0-9_-]{16,128}$/', $nonce) || ! preg_match('/^[0-9a-f]{64}$/', $signature)) {
            throw BridgeException::unauthorized('signature_invalid', 'The request signature is malformed.');
        }

        $skew = $this->skew();
        if (abs(time() - (int) $timestamp) > $skew) {
            throw BridgeException::unauthorized('signature_expired', 'The request signature has expired.');
        }

        $appKey = (string) $this->config->get('app.key', '');
        if ($appKey === '') {
            throw new BridgeException(500, 'bridge_misconfigured', 'APP_KEY is not set, so the bridge cannot verify signatures.');
        }
        $keys = Signer::keys($appKey, array_values((array) $this->config->get('app.previous_keys', [])));

        $key = Signer::verify($keys, $payload($timestamp, $nonce), $signature);
        if ($key === null) {
            throw BridgeException::unauthorized('signature_invalid', 'The request signature is invalid.');
        }

        $store = $this->cache->store($this->config->get('cognate-bridge.cache_store'));
        $driver = method_exists($store, 'getStore') ? $store->getStore() : null;
        if ($driver instanceof ArrayStore || $driver instanceof NullStore) {
            throw new BridgeException(500, 'bridge_misconfigured', 'The bridge needs a persistent cache store (file, database, redis) for replay protection; set COGNATE_BRIDGE_CACHE_STORE.');
        }
        if (! $store->add('cognate-bridge:nonce:'.$nonce, 1, $skew * 2 + 5)) {
            throw BridgeException::unauthorized('nonce_reused', 'The request nonce was already used.');
        }

        return [$nonce, $key];
    }

    private function skew(): int
    {
        return max(1, (int) $this->config->get('cognate-bridge.max_skew', 30));
    }
}
