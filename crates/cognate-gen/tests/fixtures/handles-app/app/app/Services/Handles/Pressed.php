<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Pressed
{
    public function __construct(private readonly Printed $p) {}
    public function show(): string
    {
        return $this->p->label();
    }
}
