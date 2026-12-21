<?php

declare(strict_types=1);

namespace App\Services\Handles;

final class Frame
{
    private ?Shape $s = null;
    public function fill(array $list): void
    {
        $this->s = $list[0];
    }
    public function name(): string
    {
        return $this->s?->name() ?? 'none';
    }
}
