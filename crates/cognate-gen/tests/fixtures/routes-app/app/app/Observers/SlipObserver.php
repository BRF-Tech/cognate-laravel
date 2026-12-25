<?php

namespace App\Observers;

use App\Models\Slip;

/** Stops the insert of a slip named `shut`. */
class SlipObserver
{
    public function creating(Slip $slip): bool
    {
        return $slip->name !== 'shut';
    }
}
