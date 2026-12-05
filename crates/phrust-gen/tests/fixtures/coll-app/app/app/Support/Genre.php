<?php

declare(strict_types=1);

namespace App\Support;

final class Genre
{
    /** @param list<int> $aisles */
    public function __construct(
        public readonly string $code,
        public readonly string $label,
        public readonly array $aisles,
    ) {}
}
