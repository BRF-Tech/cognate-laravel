<?php

namespace App\Observers;

use App\Models\LedgerLine;
use Illuminate\Database\Eloquent\Model;

/** Keeps a line per depot change: what moved, as Eloquent reports it after the write. */
class DepotObserver
{
    public function updated(Model $model): void
    {
        LedgerLine::create([
            'event' => 'depot.updated',
            'diff' => $model->getChanges(),
        ]);
    }
}
