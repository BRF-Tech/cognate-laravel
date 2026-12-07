<?php

declare(strict_types=1);

namespace Cognate\Bridge\Callback;

/**
 * How CallbackClient talks HTTP. CurlTransport is the default; tests bind their own.
 */
interface CallbackTransport
{
    /**
     * POSTs `$body` and returns the answer. A connection failure is status 0. Never follows a
     * redirect.
     *
     * @param  array<string, string>  $headers
     * @return array{status: int, signature: string|null, body: string}
     */
    public function post(string $url, ?string $socket, array $headers, string $body, float $timeout): array;
}
