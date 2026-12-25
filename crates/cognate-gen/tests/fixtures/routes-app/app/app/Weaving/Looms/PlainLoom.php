<?php

declare(strict_types=1);

namespace App\Weaving\Looms;

use App\Weaving\BaseLoom;

final class PlainLoom extends BaseLoom
{
    protected function name(): string
    {
        return 'plain';
    }
}
