<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Desk
{
    private Counter $c;
    public function __construct()
    {
        $this->c = new Counter;
    }
    public function peek(): Counter
    {
        return $this->c;
    }
    public function count(): int
    {
        return $this->c->count();
    }
}
