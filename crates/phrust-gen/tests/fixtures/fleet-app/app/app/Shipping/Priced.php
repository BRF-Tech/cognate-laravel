<?php

declare(strict_types=1);

namespace App\Shipping;

final class Priced
{
    public function __construct(
        public readonly int $cents,
        public readonly string $rounder,
    ) {}
}
