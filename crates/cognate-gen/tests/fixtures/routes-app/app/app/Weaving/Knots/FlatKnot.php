<?php

declare(strict_types=1);

namespace App\Weaving\Knots;

use App\Weaving\Contracts\Knot;

final class FlatKnot implements Knot
{
    public function tie(string $text): string
    {
        return '='.$text.'=';
    }
}
