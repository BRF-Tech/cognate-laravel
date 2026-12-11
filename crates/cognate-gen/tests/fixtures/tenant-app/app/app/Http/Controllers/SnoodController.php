<?php

namespace App\Http\Controllers;

use App\Models\Snood;

/** A model whose constructor writes `$this->hidden`: the model as JSON and a read of `code`. */
class SnoodController
{
    public function show(int $id)
    {
        return Snood::findOrFail($id);
    }

    public function code(int $id)
    {
        return ['v' => Snood::findOrFail($id)->code];
    }
}
