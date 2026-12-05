<?php

declare(strict_types=1);

namespace App\Services\Tally;

/** Something that counts in steps. */
interface Counter
{
    /** Moves the count by `$by` and answers it. */
    public function step(int $by): int;
}
