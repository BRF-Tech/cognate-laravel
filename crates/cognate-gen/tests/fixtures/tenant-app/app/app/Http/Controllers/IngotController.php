<?php

namespace App\Http\Controllers;

use App\Models\Ingot;

/** A model whose app parent declares an accessor and a mutator on `title`: the model as JSON, a read and a write of `title`. */
class IngotController
{
    public function show(int $id)
    {
        return Ingot::findOrFail($id);
    }

    public function title(int $id)
    {
        return ['v' => Ingot::findOrFail($id)->title];
    }

    public function storeTitle()
    {
        $ingot = Ingot::create(['title' => '  cast bar  ']);

        return ['id' => $ingot->id];
    }
}
