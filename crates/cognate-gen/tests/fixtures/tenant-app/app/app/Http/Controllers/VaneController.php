<?php

namespace App\Http\Controllers;

use App\Models\Vane;

/** A model that overrides `makeVisibleIf()`: the model as JSON. */
class VaneController
{
    public function show(int $id)
    {
        return Vane::findOrFail($id);
    }
}
