<?php

declare(strict_types=1);

namespace App\Shipping;

final class UnknownTariff extends ShippingFault
{
    public function __construct()
    {
        parent::__construct('That tariff is not offered.', 'tariff_unknown', 404);
    }
}
