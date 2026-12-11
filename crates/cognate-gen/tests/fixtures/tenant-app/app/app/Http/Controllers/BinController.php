<?php

namespace App\Http\Controllers;

use App\Models\Bin;

/** A model whose cast set isn't provable (an app parent model): the model as JSON, a read and a write of `weight`. */
class BinController
{
    public function show(int $id)
    {
        return Bin::findOrFail($id);
    }

    public function weight(int $id)
    {
        return ['v' => Bin::findOrFail($id)->weight];
    }

    public function storeWeight()
    {
        $bin = Bin::create(['weight' => 3]);

        return ['id' => $bin->id];
    }
}
