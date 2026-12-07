<?php

declare(strict_types=1);

namespace Cognate\Bridge\Transport;

use Symfony\Component\HttpFoundation\IpUtils;

/**
 * Where PHP may send a request of its own (a callback to the Rust app, a call to a package host):
 * a Unix socket (`unix:///path.sock`), plain HTTP to a loopback address (`http://127.0.0.1:8080`,
 * `http://localhost:8080`), or HTTPS anywhere else. Plain HTTP to any other address is refused.
 * The caller never follows a redirect (Curl).
 */
final class Destination
{
    /**
     * The URL of `$path` under `$base`, and the Unix socket to connect to.
     *
     * @param  string  $setting  the setting `$base` comes from, for the messages
     * @return array{0: string, 1: string|null}
     *
     * @throws InvalidDestination
     */
    public static function resolve(string $base, string $path, string $setting): array
    {
        if (str_starts_with($base, 'unix://')) {
            return ['http://localhost'.$path, substr($base, strlen('unix://'))];
        }
        $parts = parse_url($base);
        $scheme = strtolower((string) (is_array($parts) ? ($parts['scheme'] ?? '') : ''));
        $host = (string) (is_array($parts) ? ($parts['host'] ?? '') : '');
        if ($scheme === 'http') {
            $literal = trim($host, '[]');
            $loopback = $host === 'localhost'
                || (filter_var($literal, FILTER_VALIDATE_IP) !== false && IpUtils::checkIp($literal, ['127.0.0.0/8', '::1/128']));
            if (! $loopback) {
                throw new InvalidDestination("{$setting}: plain http:// is only for loopback; use https:// or a unix:// socket for another host.");
            }
        } elseif ($scheme !== 'https') {
            throw new InvalidDestination("{$setting} must be unix://, http://<loopback> or https://.");
        }

        return [rtrim($base, '/').$path, null];
    }
}
