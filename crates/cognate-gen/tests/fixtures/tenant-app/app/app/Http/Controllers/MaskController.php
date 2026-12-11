<?php

namespace App\Http\Controllers;

use App\Models\Mask;

/** A model whose literal `$visible` decides its JSON: the model as JSON and a read of `code`. */
class MaskController
{
    public function show(int $id)
    {
        return Mask::findOrFail($id);
    }

    public function code(int $id)
    {
        return ['v' => Mask::findOrFail($id)->code];
    }
}
