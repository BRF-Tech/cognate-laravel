<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Toucher
{
    public int $seen;
    public function __construct(Counter $c)
    {
        $this->seen = $c->bump();
    }
}
