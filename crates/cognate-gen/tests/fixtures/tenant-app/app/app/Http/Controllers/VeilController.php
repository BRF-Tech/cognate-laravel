<?php

namespace App\Http\Controllers;

use App\Models\Veil;

/** A model whose literal `$hidden` decides its JSON: the model as JSON and a read of `pin`. */
class VeilController
{
    public function show(int $id)
    {
        return Veil::findOrFail($id);
    }

    public function pin(int $id)
    {
        return ['v' => Veil::findOrFail($id)->pin];
    }
}
