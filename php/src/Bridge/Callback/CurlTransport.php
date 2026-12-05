<?php

declare(strict_types=1);

namespace Phrust\Bridge\Callback;

/**
 * CallbackTransport over ext-curl: no redirects, no proxy from the environment, a Unix socket
 * when one is given, the system's CA store for HTTPS.
 */
final class CurlTransport implements CallbackTransport
{
    public function post(string $url, ?string $socket, array $headers, string $body, float $timeout): array
    {
        if (! function_exists('curl_init')) {
            throw new CallbackFailed('Callbacks need ext-curl.', false);
        }
        $lines = [];
        foreach ($headers as $name => $value) {
            $lines[] = $name.': '.$value;
        }
        $signature = null;
        $handle = curl_init($url);
        $options = [
            CURLOPT_POST => true,
            CURLOPT_POSTFIELDS => $body,
            CURLOPT_HTTPHEADER => $lines,
            CURLOPT_RETURNTRANSFER => true,
            CURLOPT_FOLLOWLOCATION => false,
            CURLOPT_PROXY => '',
            CURLOPT_NOPROXY => '*',
            CURLOPT_PROTOCOLS => CURLPROTO_HTTP | CURLPROTO_HTTPS,
            CURLOPT_TIMEOUT_MS => (int) ($timeout * 1000),
            CURLOPT_CONNECTTIMEOUT_MS => (int) (min($timeout, 5.0) * 1000),
            CURLOPT_HEADERFUNCTION => static function ($curl, string $line) use (&$signature): int {
                if (stripos($line, 'x-phrust-signature:') === 0) {
                    $signature = trim(substr($line, strlen('x-phrust-signature:')));
                }

                return strlen($line);
            },
        ];
        if ($socket !== null) {
            $options[CURLOPT_UNIX_SOCKET_PATH] = $socket;
        }
        curl_setopt_array($handle, $options);
        $answer = curl_exec($handle);
        $status = $answer === false ? 0 : (int) curl_getinfo($handle, CURLINFO_RESPONSE_CODE);
        if (PHP_VERSION_ID < 80500) {
            curl_close($handle);
        }

        return ['status' => $status, 'signature' => $signature, 'body' => is_string($answer) ? $answer : ''];
    }
}
