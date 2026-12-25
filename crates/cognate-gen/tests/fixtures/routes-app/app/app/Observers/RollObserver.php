<?php

namespace App\Observers;

use App\Models\Logline;
use App\Models\Roll;

class RollObserver
{
    /** Logs the row as Laravel holds it: a date as the text it stores. */
    public function created(Roll $roll): void
    {
        Logline::create(['code' => 'rolled '.$roll->id, 'changes' => $roll->getAttributes()]);
    }
}
