<?php

namespace App\Http\Controllers;

use App\Models\Pennant;

/** A listed enum cast the model's source names through an aliased import: the model as JSON. */
class PennantController
{
    public function show(int $id)
    {
        return Pennant::findOrFail($id);
    }
}
