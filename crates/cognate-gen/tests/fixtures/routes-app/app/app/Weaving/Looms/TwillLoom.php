<?php

declare(strict_types=1);

namespace App\Weaving\Looms;

use App\Weaving\BaseLoom;

final class TwillLoom extends BaseLoom
{
    protected function name(): string
    {
        return 'twill';
    }
}
