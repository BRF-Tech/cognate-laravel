<?php

declare(strict_types=1);

namespace App\Shipping\Contracts;

interface Rounder
{
    public function describe(): string;

    public function round(int $cents): int;
}
