<?php

namespace App\Http\Controllers;

use App\Models\Ferrule;

/** A listed model with a confirmed cast per column: the model as JSON and a read of each column. */
class FerruleController
{
    public function show(int $id)
    {
        return Ferrule::findOrFail($id);
    }

    public function flag(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->flag];
    }

    public function seenAt(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->seen_at];
    }

    public function dueOn(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->due_on];
    }

    public function tags(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->tags];
    }

    public function bag(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->bag];
    }

    public function crowd(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->crowd];
    }

    public function level(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->level];
    }

    public function meta(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->meta];
    }

    public function motto(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->motto];
    }

    public function site(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->site];
    }

    public function openedAt(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->opened_at];
    }

    public function price(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->price];
    }

    public function rate(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->rate];
    }

    public function code(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->code];
    }

    public function serial(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->serial];
    }

    public function stamp(int $id)
    {
        return ['v' => Ferrule::findOrFail($id)->stamp];
    }
}
