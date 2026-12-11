<?php

namespace App\Http\Controllers;

use App\Models\Plumb;

/** A `float` cast model:show confirmed on a `numeric(8,2)` column: the model as JSON and a read of the column. */
class PlumbController
{
    public function show(int $id)
    {
        return Plumb::findOrFail($id);
    }

    public function depth(int $id)
    {
        return ['v' => Plumb::findOrFail($id)->depth];
    }
}
