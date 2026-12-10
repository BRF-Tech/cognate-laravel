<?php

namespace App\Http\Controllers;

use App\Models\Cloak;

/** A model that overrides `makeHidden()`: the model as JSON. */
class CloakController
{
    public function show(int $id)
    {
        return Cloak::findOrFail($id);
    }
}
