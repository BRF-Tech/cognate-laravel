<?php

namespace App\Http\Controllers;

use App\Models\Hauberk;

/** A model with an `#[Initialize]` method: the model as JSON and a read of `level`. */
class HauberkController
{
    public function show(int $id)
    {
        return Hauberk::findOrFail($id);
    }

    public function level(int $id)
    {
        return ['v' => Hauberk::findOrFail($id)->level];
    }
}
