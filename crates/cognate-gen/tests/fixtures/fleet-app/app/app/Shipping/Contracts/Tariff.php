<?php

declare(strict_types=1);

namespace App\Shipping\Contracts;

/** A price list a courier offers: its identifier and the class that prices a parcel with it. */
interface Tariff
{
    public function id(): string;

    public function pricerClass(): string;
}
