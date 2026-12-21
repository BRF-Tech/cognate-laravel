<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Meter implements Tally
{
    private int $n = 0;
    public function bump(): int
    {
        $this->n = $this->n + 1;
        return $this->n;
    }
    public function count(): int
    {
        return $this->n;
    }
}
