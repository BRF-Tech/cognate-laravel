<?php

declare(strict_types=1);

namespace Phrust\Bridge\Peer;

use Phrust\Bridge\Transport\Curl;

/**
 * PeerTransport over ext-curl (Phrust\Bridge\Transport\Curl): no redirects, no proxy from the
 * environment, a Unix socket when one is given.
 */
final class CurlPeerTransport implements PeerTransport
{
    public function post(string $url, ?string $socket, array $headers, string $body, float $timeout): array
    {
        if (! function_exists('curl_init')) {
            throw new PeerUnavailable('Package calls need ext-curl.');
        }

        return Curl::post($url, $socket, $headers, $body, $timeout);
    }
}
