<?php

namespace App\Observers;

use App\Models\Pot;

class PotObserver
{
    public function created(Pot $pot): void
    {
        $pot->kind = 'late';
    }
}
