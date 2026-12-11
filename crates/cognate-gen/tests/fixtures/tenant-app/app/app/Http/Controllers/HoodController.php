<?php

namespace App\Http\Controllers;

use App\Models\Hood;

/** A model that overrides `setHidden()`: the model as JSON and a read of `code`. */
class HoodController
{
    public function show(int $id)
    {
        return Hood::findOrFail($id);
    }

    public function code(int $id)
    {
        return ['v' => Hood::findOrFail($id)->code];
    }
}
