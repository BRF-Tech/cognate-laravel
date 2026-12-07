<?php

declare(strict_types=1);

namespace Cognate\Bridge\Transport;

/**
 * A POST over ext-curl, as the bridge's own requests are sent: no redirects, no proxy from the
 * environment, a Unix socket when one is given, the system's CA store for HTTPS.
 */
final class Curl
{
    /**
     * POSTs `$body` and returns the answer: its status (0 when the connection failed or timed
     * out), its headers (lowercase names, the last value of each) and its body.
     *
     * @param  array<string, string>  $headers
     * @return array{status: int, headers: array<string, string>, body: string}
     */
    public static function post(string $url, ?string $socket, array $headers, string $body, float $timeout): array
    {
        $lines = [];
        foreach ($headers as $name => $value) {
            $lines[] = $name.': '.$value;
        }
        $received = [];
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
            CURLOPT_HEADERFUNCTION => static function ($curl, string $line) use (&$received): int {
                $colon = strpos($line, ':');
                if ($colon !== false) {
                    $received[strtolower(trim(substr($line, 0, $colon)))] = trim(substr($line, $colon + 1));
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

        return ['status' => $status, 'headers' => $received, 'body' => is_string($answer) ? $answer : ''];
    }
}
