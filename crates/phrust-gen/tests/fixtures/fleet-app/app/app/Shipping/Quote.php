<?php

declare(strict_types=1);

namespace App\Shipping;

final class Quote
{
    public function __construct(
        public readonly string $zone,
        public readonly int $grams,
    ) {}
}
