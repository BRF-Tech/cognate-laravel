<?php

namespace App\Http\Controllers;

use App\Models\Pennon;

/** A model that overrides `getArrayableRelations()`: the model as JSON. */
class PennonController
{
    public function show(int $id)
    {
        return Pennon::findOrFail($id);
    }
}
