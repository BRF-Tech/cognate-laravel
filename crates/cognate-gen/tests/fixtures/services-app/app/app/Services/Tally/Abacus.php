<?php

declare(strict_types=1);

namespace App\Services\Tally;

use Illuminate\Container\Attributes\Scoped;

/** The container keeps one per request or job (`#[Scoped]`). */
#[Scoped]
final class Abacus
{
    public function twice(int $n): int
    {
        return $n * 2;
    }
}
