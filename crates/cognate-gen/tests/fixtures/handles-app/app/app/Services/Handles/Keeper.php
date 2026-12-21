<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Keeper
{
    public function __construct(private Counter $c) {}
    public function set(Counter $c): void
    {
        $this->c = $c;
    }
    public function get(): Counter
    {
        return $this->c;
    }
    public function hit(): int
    {
        return $this->c->bump();
    }
    public function count(): int
    {
        return $this->c->count();
    }
    public function viaLocal(): int
    {
        $x = $this->c;
        $x->bump();
        return $this->c->count();
    }
}
