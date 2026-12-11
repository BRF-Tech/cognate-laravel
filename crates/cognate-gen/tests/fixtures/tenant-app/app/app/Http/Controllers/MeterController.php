<?php

namespace App\Http\Controllers;

use App\Models\Meter;

/** Casts only the model's own `casts()` declares that aren't modelled exactly on their columns: the model as JSON, a read and a write of a column it leaves out (`reading`) and of one it keeps (`caption`). */
class MeterController
{
    public function show(int $id)
    {
        return Meter::findOrFail($id);
    }

    public function reading(int $id)
    {
        return ['v' => Meter::findOrFail($id)->reading];
    }

    public function caption(int $id)
    {
        return ['v' => Meter::findOrFail($id)->caption];
    }

    public function storeReading()
    {
        $meter = Meter::create(['reading' => 1.5]);

        return ['id' => $meter->id];
    }

    public function storeCaption()
    {
        $meter = Meter::create(['caption' => 'made']);

        return ['id' => $meter->id];
    }
}
