<?php

namespace App\Http\Controllers;

use App\Models\Wimple;

/** A model whose `$hidden` is a class constant: the model as JSON and a read of `code`. */
class WimpleController
{
    public function show(int $id)
    {
        return Wimple::findOrFail($id);
    }

    public function code(int $id)
    {
        return ['v' => Wimple::findOrFail($id)->code];
    }
}
