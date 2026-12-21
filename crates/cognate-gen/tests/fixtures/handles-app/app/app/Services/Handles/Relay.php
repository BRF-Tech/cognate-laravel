<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Relay
{
    private Counter $c;
    public function __construct()
    {
        $this->c = new Counter;
    }
    private function push(Counter $c): int
    {
        return $c->bump();
    }
    public function viaArg(): int
    {
        $this->push($this->c);
        return $this->c->count();
    }
}
