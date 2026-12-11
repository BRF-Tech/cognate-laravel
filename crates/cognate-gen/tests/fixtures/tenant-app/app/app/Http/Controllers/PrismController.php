<?php

namespace App\Http\Controllers;

use App\Models\Prism;

/** A model that overrides `mergeVisible()`: the model as JSON. */
class PrismController
{
    public function show(int $id)
    {
        return Prism::findOrFail($id);
    }
}
