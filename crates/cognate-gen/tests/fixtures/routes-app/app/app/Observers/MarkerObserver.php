<?php

namespace App\Observers;

use App\Models\Logline;
use App\Models\Marker;

class MarkerObserver
{
    public function saved(Marker $marker): void
    {
        Logline::create(['code' => 'saved '.$marker->name]);
    }

    public function created(Marker $marker): void
    {
        Logline::create(['code' => 'created '.$marker->name]);
    }

    public function creating(Marker $marker): void
    {
        Logline::create(['code' => 'creating '.$marker->name]);
    }

    public function saving(Marker $marker): void
    {
        Logline::create(['code' => 'saving '.$marker->name]);
    }
}
