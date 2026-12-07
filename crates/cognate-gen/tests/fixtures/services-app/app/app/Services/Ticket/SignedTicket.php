<?php

declare(strict_types=1);

namespace App\Services\Ticket;

/**
 * A short signed ticket: "t1.<base64url(json)>.<base64url(hmac)>", keyed with config('app.key').
 */
final class SignedTicket
{
    private const PREFIX = 't1';

    /**
     * @param  array<string, mixed>  $claims
     */
    public function issue(array $claims, int $now, int $ttl = 300): string
    {
        $body = $claims + ['until' => $now + $ttl];
        $head = self::PREFIX.'.'.$this->encode((string) json_encode($body, JSON_UNESCAPED_SLASHES));

        return $head.'.'.$this->encode(hash_hmac('sha256', $head, $this->secret(), true));
    }

    /**
     * @return array<string, mixed>|null
     */
    public function check(string $ticket, int $now): ?array
    {
        $parts = explode('.', $ticket);
        if (count($parts) !== 3 || $parts[0] !== self::PREFIX) {
            return null;
        }
        $head = $parts[0].'.'.$parts[1];
        if (! hash_equals($this->encode(hash_hmac('sha256', $head, $this->secret(), true)), $parts[2])) {
            return null;
        }
        $body = json_decode($this->decode($parts[1]), true);
        if (! is_array($body) || (int) ($body['until'] ?? 0) < $now) {
            return null;
        }

        return $body;
    }

    private function secret(): string
    {
        return (string) config('app.key');
    }

    private function encode(string $raw): string
    {
        return rtrim(strtr(base64_encode($raw), '+/', '-_'), '=');
    }

    private function decode(string $text): string
    {
        return (string) base64_decode(strtr($text, '-_', '+/'));
    }
}
