<?php

namespace App\Observers;

use App\Models\Keg;
use App\Models\Tub;

class TubObserver
{
    public function deleted(Tub $tub): void
    {
        Keg::create(['name' => 'gone']);
    }
}
