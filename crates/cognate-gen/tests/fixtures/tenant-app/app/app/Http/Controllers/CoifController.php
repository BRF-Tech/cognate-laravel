<?php

namespace App\Http\Controllers;

use App\Models\Coif;

/** A model whose `#[Appends]` attribute appends an accessor: the model as JSON and a read of `label`. */
class CoifController
{
    public function show(int $id)
    {
        return Coif::findOrFail($id);
    }

    public function label(int $id)
    {
        return ['v' => Coif::findOrFail($id)->label];
    }
}
