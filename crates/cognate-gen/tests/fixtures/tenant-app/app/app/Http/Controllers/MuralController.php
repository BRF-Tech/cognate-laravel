<?php

namespace App\Http\Controllers;

use App\Models\Mural;

/** A JSON column whose cast a trait declares: a read of `layers`, the model as JSON, and create() with an array value. */
class MuralController
{
    public function layers(int $id)
    {
        return ['layers' => Mural::findOrFail($id)->layers];
    }

    public function show(int $id)
    {
        return Mural::findOrFail($id);
    }

    public function store()
    {
        $mural = Mural::create(['title' => 'made', 'layers' => ['grid' => true, 'marks' => [1, 2]]]);

        return ['id' => $mural->id];
    }
}
