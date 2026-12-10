<?php

namespace App\Http\Controllers;

use App\Models\Drape;

/** A model that overrides `mergeHidden()`: the model as JSON. */
class DrapeController
{
    public function show(int $id)
    {
        return Drape::findOrFail($id);
    }
}
