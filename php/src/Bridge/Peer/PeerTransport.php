<?php

declare(strict_types=1);

namespace Cognate\Bridge\Peer;

/**
 * How PeerClient talks HTTP. CurlPeerTransport is the default; tests bind their own.
 */
interface PeerTransport
{
    /**
     * POSTs `$body` and returns the answer: its status (0 when the connection failed or timed
     * out), its headers (lowercase names) and its body. Never follows a redirect.
     *
     * @param  array<string, string>  $headers
     * @return array{status: int, headers: array<string, string>, body: string}
     */
    public function post(string $url, ?string $socket, array $headers, string $body, float $timeout): array;
}
