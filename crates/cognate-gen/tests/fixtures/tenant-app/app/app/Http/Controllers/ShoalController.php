<?php

namespace App\Http\Controllers;

use App\Models\Shoal;
use Illuminate\Http\Request;

/** Time columns without a date cast on PostgreSQL: text written where the time table proves the bytes, a column type it doesn't cover, and the model as JSON. */
class ShoalController
{
    public function store(Request $request)
    {
        Shoal::create(['label' => 'made', 'spotted_at' => $request->input('at')]);

        return ['made' => true];
    }

    public function storeFine(Request $request)
    {
        Shoal::create(['label' => 'made', 'fine_at' => $request->input('at')]);

        return ['made' => true];
    }

    public function show(int $id)
    {
        return Shoal::findOrFail($id);
    }

    public function storeDay(Request $request)
    {
        Shoal::create(['label' => 'made', 'spotted_on' => $request->input('on')]);

        return ['made' => true];
    }
}
