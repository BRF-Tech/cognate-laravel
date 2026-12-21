<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Late
{
    private Counter $c;
    public function __construct(Counter $c)
    {
        $this->c = $c;
        $c->bump();
    }
    public function count(): int
    {
        return $this->c->count();
    }
}
