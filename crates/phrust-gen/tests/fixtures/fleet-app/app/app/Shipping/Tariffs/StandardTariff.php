<?php

declare(strict_types=1);

namespace App\Shipping\Tariffs;

use App\Shipping\Contracts\Tariff;
use App\Shipping\Pricers\FlatPricer;

final class StandardTariff implements Tariff
{
    public function id(): string
    {
        return 'standard';
    }

    public function pricerClass(): string
    {
        return FlatPricer::class;
    }
}
