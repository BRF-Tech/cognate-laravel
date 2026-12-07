<?php

declare(strict_types=1);

namespace App\Support;

/** Which catalog page a kind of listing prints with. */
final class PageStyle
{
    public function __construct(public readonly string $kind) {}

    public function view(): string
    {
        return 'catalog::'.$this->kind;
    }

    public function size(): int
    {
        return strlen($this->kind) * 2;
    }
}
