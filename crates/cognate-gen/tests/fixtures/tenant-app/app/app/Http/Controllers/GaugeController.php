<?php

namespace App\Http\Controllers;

use App\Models\Gauge;

/** Casts only the model's own `casts()` declares, each modelled exactly on its column: the model as JSON, a read and a write of each column. */
class GaugeController
{
    public function show(int $id)
    {
        return Gauge::findOrFail($id);
    }

    public function pitch(int $id)
    {
        return ['v' => Gauge::findOrFail($id)->pitch];
    }

    public function storePitch()
    {
        $gauge = Gauge::create(['pitch' => 1.5]);

        return ['id' => $gauge->id];
    }

    public function tally(int $id)
    {
        return ['v' => Gauge::findOrFail($id)->tally];
    }

    public function storeTally()
    {
        $gauge = Gauge::create(['tally' => 3]);

        return ['id' => $gauge->id];
    }

    public function caption(int $id)
    {
        return ['v' => Gauge::findOrFail($id)->caption];
    }

    public function storeCaption()
    {
        $gauge = Gauge::create(['caption' => 'made']);

        return ['id' => $gauge->id];
    }

    public function armed(int $id)
    {
        return ['v' => Gauge::findOrFail($id)->armed];
    }

    public function storeArmed()
    {
        $gauge = Gauge::create(['armed' => true]);

        return ['id' => $gauge->id];
    }

    public function loggedAt(int $id)
    {
        return ['v' => Gauge::findOrFail($id)->logged_at];
    }

    public function storeLoggedAt()
    {
        $gauge = Gauge::create(['logged_at' => now()]);

        return ['id' => $gauge->id];
    }

    public function loggedOn(int $id)
    {
        return ['v' => Gauge::findOrFail($id)->logged_on];
    }

    public function storeLoggedOn()
    {
        $gauge = Gauge::create(['logged_on' => now()]);

        return ['id' => $gauge->id];
    }

    public function ballast(int $id)
    {
        return ['v' => Gauge::findOrFail($id)->ballast];
    }

    public function storeBallast()
    {
        $gauge = Gauge::create(['ballast' => '12.50']);

        return ['id' => $gauge->id];
    }
}
