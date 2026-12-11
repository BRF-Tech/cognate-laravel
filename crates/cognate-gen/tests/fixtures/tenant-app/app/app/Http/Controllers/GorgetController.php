<?php

namespace App\Http\Controllers;

use App\Models\Gorget;

/** A model that overrides `getArrayableAppends()`: the model as JSON. */
class GorgetController
{
    public function show(int $id)
    {
        return Gorget::findOrFail($id);
    }
}
