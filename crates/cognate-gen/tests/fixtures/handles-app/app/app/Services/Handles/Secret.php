<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Secret
{
    public function __construct(private readonly int $x) {}
    public function x(): int
    {
        return $this->x;
    }
}
