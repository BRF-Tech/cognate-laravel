<?php

namespace App\Http\Controllers;

use App\Models\Sash;

/** A model that overrides `getArrayableAttributes()`: the model as JSON. */
class SashController
{
    public function show(int $id)
    {
        return Sash::findOrFail($id);
    }
}
