<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Sharer
{
    private Counter $c;
    private Crate $crate;
    public function __construct(Counter $c)
    {
        $this->c = $c;
        $this->crate = new Crate($c);
    }
    public function run(): int
    {
        $this->c->bump();
        return $this->crate->inner->count();
    }
}
