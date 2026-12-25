<?php

declare(strict_types=1);

namespace App\Weaving\Contracts;

interface Knot
{
    public function tie(string $text): string;
}
