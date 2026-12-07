<?php

declare(strict_types=1);

namespace App\Shipping\Contracts;

use App\Shipping\Priced;
use App\Shipping\Quote;

interface Pricer
{
    public function price(Quote $quote): Priced;
}
