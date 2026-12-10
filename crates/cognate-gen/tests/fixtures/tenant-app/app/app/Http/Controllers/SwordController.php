<?php

namespace App\Http\Controllers;

use App\Models\Sword;

/** Relations of `Sword` keyed on columns the related models leave out, queried and eager-loaded. */
class SwordController
{
    public function show(int $id)
    {
        return Sword::findOrFail($id);
    }

    public function scabbard(int $id)
    {
        return Sword::findOrFail($id)->scabbard()->first();
    }

    public function scabbards(int $id)
    {
        return Sword::findOrFail($id)->scabbards()->get();
    }

    public function withScabbards(int $id)
    {
        return Sword::with('scabbards')->findOrFail($id);
    }

    public function scabbardsLoaded(int $id)
    {
        return Sword::with('scabbards')->findOrFail($id)->scabbards;
    }

    public function withTassel(int $id)
    {
        return Sword::with('tassel')->findOrFail($id);
    }

    public function withTassels(int $id)
    {
        return Sword::with('tassels')->findOrFail($id);
    }
}
