<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class BodyKeeper
{
    private Counter $c;
    public function __construct(Counter $c)
    {
        $this->c = $c;
    }
    public function count(): int
    {
        return $this->c->count();
    }
}
