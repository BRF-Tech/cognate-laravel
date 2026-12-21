<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Idle
{
    private int $n = 3;
    public function set(int $n): void
    {
        $this->n = $n;
    }
    public function n(): int
    {
        return $this->n;
    }
}
