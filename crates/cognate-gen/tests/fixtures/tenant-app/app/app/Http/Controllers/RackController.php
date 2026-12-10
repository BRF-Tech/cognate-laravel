<?php

namespace App\Http\Controllers;

use App\Models\Rack;

/** A listed model whose JSON embeds `Shroud`s through a loaded relation. */
class RackController
{
    public function show(int $id)
    {
        return Rack::with('shrouds')->findOrFail($id);
    }
}
