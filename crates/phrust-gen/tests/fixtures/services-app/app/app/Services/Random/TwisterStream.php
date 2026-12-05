<?php

declare(strict_types=1);

namespace App\Services\Random;

/**
 * Seeded numbers from PHP's Mersenne Twister.
 */
final class TwisterStream implements Stream
{
    private int $count = 0;

    public function __construct(int $seed, bool $legacy = false)
    {
        mt_srand($seed, $legacy ? MT_RAND_PHP : MT_RAND_MT19937);
    }

    public function next(): float
    {
        $this->count++;

        return mt_rand() / (mt_getrandmax() + 1);
    }

    public function taken(): int
    {
        return $this->count;
    }

    /** A die roll and a wide-range number, to exercise both range paths. */
    public function dice(int $sides): array
    {
        return [mt_rand(1, $sides), mt_rand(-1000000, PHP_INT_MAX), mt_rand(0, 255)];
    }

    public static function raw(int $seed, int $n): array
    {
        mt_srand($seed);
        $out = [];
        for ($i = 0; $i < $n; $i++) {
            $out[] = mt_rand();
        }

        return $out;
    }
}
