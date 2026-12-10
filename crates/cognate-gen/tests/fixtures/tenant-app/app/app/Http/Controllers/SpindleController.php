<?php

namespace App\Http\Controllers;

use App\Models\Spindle;

/** A model whose key's cast only its own source declares and isn't modelled exactly on the key's type: found by its key, bound from the route, and created. */
class SpindleController
{
    public function show(int $id)
    {
        return Spindle::findOrFail($id);
    }

    public function fiber(Spindle $spindle)
    {
        return ['v' => $spindle->fiber];
    }

    public function store()
    {
        $spindle = Spindle::create(['fiber' => 'made']);

        return ['id' => $spindle->id];
    }
}
