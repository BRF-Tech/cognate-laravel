<?php

namespace App\Observers;

use App\Support\Logbook;
use Illuminate\Database\Eloquent\Model;

/** Writes a logbook line for each model the harbour keeps: what a create set, what an update changed. */
class LogbookObserver
{
    public function created(Model $model): void
    {
        Logbook::write('created', $model, $model->getAttributes());
    }

    public function updated(Model $model): void
    {
        Logbook::write('updated', $model, $model->getChanges());
    }
}
