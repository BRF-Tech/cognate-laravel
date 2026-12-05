<?php

declare(strict_types=1);

namespace App\Shipping\Pricers;

use App\Shipping\BasePricer;

final class FlatPricer extends BasePricer
{
    protected function perGram(): int
    {
        return 2;
    }
}
