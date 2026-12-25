<?php

declare(strict_types=1);

namespace App\Weaving\Patterns;

use App\Weaving\Contracts\Pattern;
use App\Weaving\Looms\PlainLoom;

final class PlainPattern implements Pattern
{
    public function id(): string
    {
        return 'plain';
    }

    public function loomClass(): string
    {
        return PlainLoom::class;
    }
}
