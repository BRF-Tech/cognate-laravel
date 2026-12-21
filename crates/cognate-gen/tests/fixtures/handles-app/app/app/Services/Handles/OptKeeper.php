<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class OptKeeper
{
    private ?Counter $c = null;
    public function put(Counter $c): void
    {
        $this->c = $c;
    }
    public function maybe(): ?Counter
    {
        return $this->c;
    }
    public function seen(): int
    {
        return $this->c?->count() ?? -1;
    }
}
