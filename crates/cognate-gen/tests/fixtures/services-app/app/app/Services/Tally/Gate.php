<?php

declare(strict_types=1);

namespace App\Services\Tally;

/** A limit check a counter inherits. */
class Gate
{
    /** `$n` while it is below `$limit`; past it, PHP's return type check fails. */
    public function below(int $n, int $limit): int
    {
        if ($n < $limit) {
            return $n;
        }
    }
}
