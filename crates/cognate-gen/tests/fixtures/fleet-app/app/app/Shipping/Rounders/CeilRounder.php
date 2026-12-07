<?php

declare(strict_types=1);

namespace App\Shipping\Rounders;

use App\Shipping\Contracts\Rounder;

/** Up to the next 50 cents. */
final class CeilRounder implements Rounder
{
    public function describe(): string
    {
        return 'ceil-50';
    }

    public function round(int $cents): int
    {
        return intdiv($cents + 49, 50) * 50;
    }
}
