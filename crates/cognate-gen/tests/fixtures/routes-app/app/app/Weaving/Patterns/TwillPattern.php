<?php

declare(strict_types=1);

namespace App\Weaving\Patterns;

use App\Weaving\Contracts\Pattern;
use App\Weaving\Looms\TwillLoom;

final class TwillPattern implements Pattern
{
    public function id(): string
    {
        return 'twill';
    }

    public function loomClass(): string
    {
        return TwillLoom::class;
    }
}
