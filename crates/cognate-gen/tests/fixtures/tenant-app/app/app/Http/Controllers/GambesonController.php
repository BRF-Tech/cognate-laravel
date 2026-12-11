<?php

namespace App\Http\Controllers;

use App\Models\Gambeson;

/** A model whose `#[Hidden]` attribute hides two columns: the model as JSON and a read of `name`. */
class GambesonController
{
    public function show(int $id)
    {
        return Gambeson::findOrFail($id);
    }

    public function name(int $id)
    {
        return ['v' => Gambeson::findOrFail($id)->name];
    }
}
