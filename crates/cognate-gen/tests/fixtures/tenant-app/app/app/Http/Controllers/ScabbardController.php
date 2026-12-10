<?php

namespace App\Http\Controllers;

use App\Models\Scabbard;
use Illuminate\Http\Request;

/** `Scabbard::sword()`, keyed on `sword_id`, which `Scabbard` leaves out: eager-loaded and read; writes whose keys are computed, beside literal ones. */
class ScabbardController
{
    public function sword(int $id)
    {
        return Scabbard::with('sword')->findOrFail($id)->sword;
    }

    public function store(Request $request)
    {
        $s = Scabbard::create($request->all());
        return $s->id;
    }

    public function storeLabel()
    {
        $s = Scabbard::create(['label' => 'plain']);
        return $s->id;
    }

    public function rename(Request $request, int $id)
    {
        $s = Scabbard::findOrFail($id);
        $s->update($request->all());
        return $s->id;
    }

    public function relabel(int $id)
    {
        $s = Scabbard::findOrFail($id);
        $s->update(['label' => 'plain']);
        return $s->id;
    }

    public function fill(Request $request, int $id)
    {
        $s = Scabbard::findOrFail($id);
        $s->fill($request->all());
        $s->save();
        return $s->id;
    }

    public function keep(Request $request)
    {
        $s = Scabbard::firstOrCreate($request->all());
        return $s->id;
    }

    public function merge(Request $request)
    {
        $s = Scabbard::updateOrCreate(['label' => 'plain'], $request->all());
        return $s->id;
    }

    public function draft(Request $request)
    {
        $s = Scabbard::firstOrNew($request->all());
        $s->save();
        return $s->id;
    }

    public function bulk(Request $request)
    {
        return Scabbard::where('label', 'plain')->update($request->all());
    }

    public function validatedStore(Request $request)
    {
        $data = $request->validate(['label' => 'required|string']);
        $s = Scabbard::create($data);
        return $s->id;
    }
}
