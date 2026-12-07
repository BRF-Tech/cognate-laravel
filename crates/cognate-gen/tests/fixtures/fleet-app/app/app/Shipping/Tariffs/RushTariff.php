<?php

declare(strict_types=1);

namespace App\Shipping\Tariffs;

use App\Shipping\Contracts\Tariff;
use App\Shipping\Pricers\ExpressPricer;

final class RushTariff implements Tariff
{
    public function id(): string
    {
        return 'rush';
    }

    public function pricerClass(): string
    {
        return ExpressPricer::class;
    }
}
