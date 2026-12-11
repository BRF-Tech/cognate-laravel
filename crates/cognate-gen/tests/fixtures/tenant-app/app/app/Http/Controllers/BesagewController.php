<?php

namespace App\Http\Controllers;

use App\Models\Besagew;

/** `Besagew`, whose `id` column is left out beside its key: PHP keeps the model. */
class BesagewController
{
    public function show(string $code)
    {
        return Besagew::findOrFail($code)->label;
    }
}
