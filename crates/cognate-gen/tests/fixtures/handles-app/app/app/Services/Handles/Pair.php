<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Pair
{
    private Counter $a;
    private Counter $b;
    public function __construct(Counter $c)
    {
        $this->a = $c;
        $this->b = $c;
    }
    public function run(): int
    {
        $this->a->bump();
        return $this->b->count();
    }
}
