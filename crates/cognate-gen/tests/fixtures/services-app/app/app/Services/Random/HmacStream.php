<?php

declare(strict_types=1);

namespace App\Services\Random;

/**
 * Reproducible numbers from a secret and a public salt: the n-th number is the first 32 bits
 * of HMAC-SHA256(secret, "salt|round|n") over 2^32.
 */
final class HmacStream implements Stream
{
    public const SCALE = 4294967296;

    private int $n = 0;

    /** @var list<array{n:int, mac:string, value:string}> */
    private array $log = [];

    public function __construct(
        private readonly string $secret,
        private readonly string $salt,
        private readonly int $round,
        private readonly bool $keepLog = false,
    ) {}

    public function next(): float
    {
        $mac = hash_hmac('sha256', $this->salt.'|'.$this->round.'|'.$this->n, $this->secret);
        $value = ((int) hexdec(substr($mac, 0, 8))) / self::SCALE;
        if ($this->keepLog) {
            $this->log[] = ['n' => $this->n, 'mac' => $mac, 'value' => sprintf('%.10f', $value)];
        }
        $this->n++;

        return $value;
    }

    public function taken(): int
    {
        return $this->n;
    }

    /** @return list<array{n:int, mac:string, value:string}> */
    public function log(): array
    {
        return $this->log;
    }

    public static function fingerprint(string $secret): string
    {
        return hash('sha256', $secret);
    }
}
