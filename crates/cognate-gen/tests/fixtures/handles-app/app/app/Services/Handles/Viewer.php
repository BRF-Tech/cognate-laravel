<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Viewer
{
    public function __construct(private readonly Counter $c) {}
    public function seen(): int
    {
        return $this->c->count();
    }
}
