<?php

namespace App\Http\Controllers;

use App\Models\Tabard;

/** A model that overrides `getArrayableItems()`: the model as JSON. */
class TabardController
{
    public function show(int $id)
    {
        return Tabard::findOrFail($id);
    }
}
