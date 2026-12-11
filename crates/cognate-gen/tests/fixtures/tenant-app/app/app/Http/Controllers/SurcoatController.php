<?php

namespace App\Http\Controllers;

use App\Models\Surcoat;

/** A model whose `#[WithoutTimestamps]` attribute changes its cast set: the model as JSON and a read of `label`. */
class SurcoatController
{
    public function show(int $id)
    {
        return Surcoat::findOrFail($id);
    }

    public function label(int $id)
    {
        return ['v' => Surcoat::findOrFail($id)->label];
    }
}
