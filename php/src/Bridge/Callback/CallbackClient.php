<?php

declare(strict_types=1);

namespace Phrust\Bridge\Callback;

use Illuminate\Contracts\Config\Repository as Config;
use Phrust\Bridge\Responder;
use Phrust\Bridge\Signer;
use stdClass;
use Symfony\Component\HttpFoundation\IpUtils;

/**
 * Sends a signed callback to the Rust app: `POST {callback.url}/{callback.prefix}/callback/{name}`,
 * body `{"data", "id", "name", "sent_at"}`, signed like a bridge request under its own context
 * (Signer::callbackPayload, endpoint `callback/<name>`). The Rust app answers
 * `{"ok": true, "result"}` signed over the nonce, the status and the body
 * (Signer::callbackResponsePayload); anything else is a CallbackFailed.
 *
 * Where it may go: a Unix socket (`unix:///path.sock`), plain HTTP to a loopback address
 * (`http://127.0.0.1:8080`, `http://localhost:8080`), or HTTPS anywhere else. Plain HTTP to any
 * other address is refused, and redirects are never followed.
 */
final class CallbackClient
{
    private const NAME = '/^[a-z][a-z0-9_]*(?:[.-][a-z][a-z0-9_]*)*$/';

    public function __construct(
        private readonly Config $config,
        private readonly CallbackTransport $transport,
    ) {
    }

    public static function validName(string $name): bool
    {
        return strlen($name) <= 100 && preg_match(self::NAME, $name) === 1;
    }

    /**
     * Sends the callback now and returns the Rust handler's result.
     *
     * @throws ReentryRefused while PHP handles a request from the Rust app
     * @throws CallbackFailed when the Rust app didn't accept it
     */
    public function send(string $name, mixed $data, string $id): mixed
    {
        if (! self::validName($name)) {
            throw new \InvalidArgumentException("`{$name}` isn't a callback name: lowercase words joined by `.` or `-`.");
        }
        if (Reentry::active()) {
            throw ReentryRefused::forCallback($name);
        }

        [$url, $socket] = $this->target($name);
        $body = Responder::encode(['data' => $data ?? new stdClass, 'id' => $id, 'name' => $name, 'sent_at' => time()]);
        $timestamp = (string) time();
        $nonce = bin2hex(random_bytes(16));
        $keys = Signer::keys((string) $this->config->get('app.key', ''), array_values((array) $this->config->get('app.previous_keys', [])));
        $signature = Signer::sign($keys[0], Signer::callbackPayload('callback/'.$name, $timestamp, $nonce, $body));

        $answer = $this->transport->post($url, $socket, [
            'Content-Type' => 'application/json',
            'Accept' => 'application/json',
            'X-Phrust-Timestamp' => $timestamp,
            'X-Phrust-Nonce' => $nonce,
            'X-Phrust-Signature' => $signature,
            'X-Phrust-Callback-Id' => $id,
        ], $body, max(1.0, (float) $this->config->get('phrust-bridge.callback.timeout', 10)));

        $status = $answer['status'];
        $signed = is_string($answer['signature'])
            && Signer::verify($keys, Signer::callbackResponsePayload($nonce, $status, $answer['body']), strtolower($answer['signature'])) !== null;
        if ($status >= 200 && $status < 300) {
            if (! $signed) {
                throw new CallbackFailed("The answer to the callback `{$name}` isn't signed: is phrust-bridge.callback.url the Rust app, with the same APP_KEY?", false, $status);
            }
            $decoded = json_decode($answer['body'], true);

            return is_array($decoded) ? ($decoded['result'] ?? null) : null;
        }

        $retryable = $status === 0 || $status === 408 || $status === 429 || $status >= 500;
        $why = match (true) {
            $status === 0 => 'the Rust app could not be reached',
            $status === 404 => 'the Rust app has no such callback (Callbacks::on), or refused the transport',
            $status === 401 => 'the Rust app refused the signature (APP_KEY, clock)',
            default => "the Rust app answered {$status}",
        };

        throw new CallbackFailed("The callback `{$name}` failed: {$why}.", $retryable, $status === 0 ? null : $status);
    }

    /**
     * @return array{0: string, 1: string|null} the URL, and the Unix socket to connect to
     */
    private function target(string $name): array
    {
        $base = trim((string) $this->config->get('phrust-bridge.callback.url', ''));
        if ($base === '') {
            throw new CallbackFailed('phrust-bridge.callback.url (PHRUST_BRIDGE_CALLBACK_URL) is not set.', false);
        }
        $prefix = trim((string) $this->config->get('phrust-bridge.callback.prefix', '_phrust'), '/');
        $path = '/'.$prefix.'/callback/'.$name;

        if (str_starts_with($base, 'unix://')) {
            return ['http://localhost'.$path, substr($base, strlen('unix://'))];
        }
        $parts = parse_url($base);
        $scheme = strtolower((string) ($parts['scheme'] ?? ''));
        $host = (string) ($parts['host'] ?? '');
        if ($scheme === 'http') {
            $literal = trim($host, '[]');
            $loopback = $host === 'localhost'
                || (filter_var($literal, FILTER_VALIDATE_IP) !== false && IpUtils::checkIp($literal, ['127.0.0.0/8', '::1/128']));
            if (! $loopback) {
                throw new CallbackFailed('phrust-bridge.callback.url: plain http:// is only for loopback; use https:// or a unix:// socket for another host.', false);
            }
        } elseif ($scheme !== 'https') {
            throw new CallbackFailed('phrust-bridge.callback.url must be unix://, http://<loopback> or https://.', false);
        }

        return [rtrim($base, '/').$path, null];
    }
}
