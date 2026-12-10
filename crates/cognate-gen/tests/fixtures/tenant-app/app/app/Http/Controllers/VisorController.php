<?php

namespace App\Http\Controllers;

use App\Models\Visor;

/** A model that overrides `setVisible()`: the model as JSON. */
class VisorController
{
    public function show(int $id)
    {
        return Visor::findOrFail($id);
    }
}
