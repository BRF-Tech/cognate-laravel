<?php

namespace App\Http\Controllers;

use App\Models\Cuisse;
use Illuminate\Support\Facades\Gate;

/** `Cuisse`, whose `#[UsePolicy]` names another policy than the convention's: authorized, then read. */
class CuisseController
{
    public function show(int $id)
    {
        $cuisse = Cuisse::findOrFail($id);
        Gate::authorize('view', $cuisse);

        return $cuisse->label;
    }
}
