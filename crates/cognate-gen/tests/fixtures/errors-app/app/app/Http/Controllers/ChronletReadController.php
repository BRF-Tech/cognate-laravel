<?php

namespace App\Http\Controllers;

use App\Models\Chronlet;

/** `Chronlet` read: its `wstamp` (model:show lists it without the cast the model's own `casts()` declares) and the model as JSON. */
class ChronletReadController
{
    public function wstamp(Chronlet $chronlet)
    {
        return ['v' => $chronlet->wstamp];
    }

    public function show(Chronlet $chronlet)
    {
        return $chronlet;
    }
}
