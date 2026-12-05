<?php

declare(strict_types=1);

namespace App\Shipping\Rounders;

use App\Shipping\Contracts\Rounder;

final class ExactRounder implements Rounder
{
    public function describe(): string
    {
        return 'exact';
    }

    public function round(int $cents): int
    {
        return $cents;
    }
}
