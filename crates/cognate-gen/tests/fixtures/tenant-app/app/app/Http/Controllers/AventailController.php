<?php

namespace App\Http\Controllers;

use App\Models\Aventail;

/** A model with an attribute of the app's own: the model as JSON and a read of `label`. */
class AventailController
{
    public function show(int $id)
    {
        return Aventail::findOrFail($id);
    }

    public function label(int $id)
    {
        return ['v' => Aventail::findOrFail($id)->label];
    }
}
