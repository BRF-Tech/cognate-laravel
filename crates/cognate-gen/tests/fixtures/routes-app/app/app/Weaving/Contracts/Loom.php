<?php

declare(strict_types=1);

namespace App\Weaving\Contracts;

use App\Weaving\Draft;

interface Loom
{
    public function draft(int $part, string $zone): Draft;
}
