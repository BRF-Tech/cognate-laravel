<?php

declare(strict_types=1);

namespace App\Services\Random;

/**
 * A source of numbers in [0, 1).
 */
interface Stream
{
    public function next(): float;

    public function taken(): int;
}
