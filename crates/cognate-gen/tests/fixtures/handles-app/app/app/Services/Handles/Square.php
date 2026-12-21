<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Square extends Shape
{
    public function name(): string
    {
        return 'square';
    }
}
