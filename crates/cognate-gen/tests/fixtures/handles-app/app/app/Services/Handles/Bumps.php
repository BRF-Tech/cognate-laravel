<?php

declare(strict_types=1);

namespace App\Services\Handles;

trait Bumps
{
    private int $up = 0;
    public function up(): int
    {
        $this->up = $this->up + 1;
        return $this->up;
    }
    public function n(): int
    {
        return $this->up;
    }
}
