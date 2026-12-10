<?php

namespace App\Observers;

use App\Models\Heirlet;
use App\Models\Heirlog;

/** Logs what a create of a `Heirlet` set (its raw attributes), and each update that wrote a row. */
class HeirletObserver
{
    public function created(Heirlet $heirlet): void
    {
        Heirlog::query()->create(['kind' => 'created', 'noted' => $heirlet->getAttributes()]);
    }

    public function updated(Heirlet $heirlet): void
    {
        Heirlog::query()->create(['kind' => 'updated', 'noted' => ['code' => $heirlet->code]]);
    }
}
