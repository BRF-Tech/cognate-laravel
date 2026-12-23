<?php

namespace App\Observers;

use App\Models\Urn;

class UrnObserver
{
    public function creating(Urn $urn): void
    {
        $urn->kind = 'seen';
    }
}
