<?php

namespace App\Http\Controllers;

use App\Models\Jupon;

/** A model whose `#[Visible]` attribute leaves `code` out of its JSON: the model as JSON and a read of `code`. */
class JuponController
{
    public function show(int $id)
    {
        return Jupon::findOrFail($id);
    }

    public function code(int $id)
    {
        return ['v' => Jupon::findOrFail($id)->code];
    }
}
