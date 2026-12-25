<?php

namespace App\Observers;

use App\Models\Buoy;
use App\Models\Logline;
use App\Models\Twin;

/** Logs what happens to a buoy; some names make one of its methods fail. */
class BuoyObserver
{
    public function creating(Buoy $buoy): void
    {
        if ($buoy->name === 'sunk') {
            throw new \LogicException('Sunk');
        }
        // Another request's row, written between the look and the insert.
        if ($buoy->name === 'raced') {
            Twin::create(['name' => $buoy->name]);
        }

        Logline::create(['code' => 'creating '.$buoy->name]);
    }

    public function created(Buoy $buoy): void
    {
        if ($buoy->name === 'cursed') {
            throw new \LogicException('Cursed');
        }

        // `created twice` is taken: the log's unique index refuses it.
        Logline::create(['code' => 'created '.$buoy->name, 'changes' => $buoy->getAttributes()]);
    }

    public function updated(Buoy $buoy): void
    {
        Logline::create(['code' => 'updated '.$buoy->name.' '.$buoy->depth]);
    }

    public function saved(Buoy $buoy): void
    {
        Logline::create(['code' => 'saved '.$buoy->name.' '.$buoy->id]);
    }
}
