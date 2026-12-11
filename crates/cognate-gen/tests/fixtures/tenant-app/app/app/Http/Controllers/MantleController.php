<?php

namespace App\Http\Controllers;

use App\Models\Mantle;

/** A model that overrides `makeHiddenIf()`: the model as JSON. */
class MantleController
{
    public function show(int $id)
    {
        return Mantle::findOrFail($id);
    }
}
