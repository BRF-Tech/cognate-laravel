<?php

namespace App\Support;

use App\Models\Stamped;

/** A value whose computation writes a row. */
class Ranks
{
    public static function next(string $code): int
    {
        Stamped::create(['label' => $code, 'hits' => 1]);

        return 9;
    }
}
