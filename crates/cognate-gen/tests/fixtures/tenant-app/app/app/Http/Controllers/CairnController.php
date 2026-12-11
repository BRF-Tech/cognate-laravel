<?php

namespace App\Http\Controllers;

use App\Models\Cairn;

/** A model whose table the schema that was read doesn't have: the model as JSON. */
class CairnController
{
    public function show(int $id)
    {
        return Cairn::findOrFail($id);
    }
}
