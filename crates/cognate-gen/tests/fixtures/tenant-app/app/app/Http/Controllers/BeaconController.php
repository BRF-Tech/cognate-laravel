<?php

namespace App\Http\Controllers;

use App\Models\Beacon;

/** A model that overrides `makeVisible()`: the model as JSON. */
class BeaconController
{
    public function show(int $id)
    {
        return Beacon::findOrFail($id);
    }
}
