<?php

namespace App\Http\Controllers;

use App\Models\Brigandine;

/** A model whose `#[Table]` attribute changes its key: the model as JSON and a read of `label`. */
class BrigandineController
{
    public function show(int $id)
    {
        return Brigandine::findOrFail($id);
    }

    public function label(int $id)
    {
        return ['v' => Brigandine::findOrFail($id)->label];
    }
}
