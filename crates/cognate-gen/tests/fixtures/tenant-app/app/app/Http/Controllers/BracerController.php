<?php

namespace App\Http\Controllers;

use App\Models\Bracer;
use App\Models\Vambrace;

/** Models carrying Eloquent's mass-assignment attributes, shown as JSON. */
class BracerController
{
    public function show(int $id)
    {
        return Bracer::findOrFail($id);
    }

    public function vambrace(int $id)
    {
        return Vambrace::findOrFail($id);
    }
}
