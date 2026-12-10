<?php

namespace App\Http\Controllers;

use App\Models\Cowl;

/** A model that overrides `getVisible()`: the model as JSON and a read of `code`. */
class CowlController
{
    public function show(int $id)
    {
        return Cowl::findOrFail($id);
    }

    public function code(int $id)
    {
        return ['v' => Cowl::findOrFail($id)->code];
    }
}
