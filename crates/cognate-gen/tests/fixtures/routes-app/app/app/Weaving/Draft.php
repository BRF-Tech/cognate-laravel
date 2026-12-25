<?php

declare(strict_types=1);

namespace App\Weaving;

final class Draft
{
    public function __construct(
        public readonly string $share,
        public readonly string $label,
        public readonly string $knot,
    ) {}
}
