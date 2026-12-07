<?php

declare(strict_types=1);

namespace Cognate\Bridge\Callback;

use Cognate\Bridge\Transport\Curl;

/**
 * CallbackTransport over ext-curl: no redirects, no proxy from the environment, a Unix socket
 * when one is given, the system's CA store for HTTPS (Cognate\Bridge\Transport\Curl).
 */
final class CurlTransport implements CallbackTransport
{
    public function post(string $url, ?string $socket, array $headers, string $body, float $timeout): array
    {
        if (! function_exists('curl_init')) {
            throw new CallbackFailed('Callbacks need ext-curl.', false);
        }
        $answer = Curl::post($url, $socket, $headers, $body, $timeout);

        return ['status' => $answer['status'], 'signature' => $answer['headers']['x-cognate-bridge-signature'] ?? null, 'body' => $answer['body']];
    }
}
