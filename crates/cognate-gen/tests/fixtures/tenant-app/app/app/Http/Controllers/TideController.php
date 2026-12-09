<?php

namespace App\Http\Controllers;

use App\Models\Driftlog;
use App\Models\Kelpbed;
use App\Models\Tidemark;

/** Models with a `timestamp(0) with time zone` column in an app whose zone comes from the environment: the model as JSON, a read and a write of the column. */
class TideController
{
    public function markShow(int $id)
    {
        return Tidemark::findOrFail($id);
    }

    public function markNoted(int $id)
    {
        return ['v' => Tidemark::findOrFail($id)->noted_at];
    }

    public function markCreate()
    {
        $mark = Tidemark::create(['label' => 'made', 'noted_at' => now()]);

        return ['id' => $mark->id];
    }

    public function kelpShow(int $id)
    {
        return Kelpbed::findOrFail($id);
    }

    public function driftShow(int $id)
    {
        return Driftlog::findOrFail($id);
    }

    /** A query by the hidden `serial`: PHP's JSON shows neither `serial` nor `sealed_at`. */
    public function driftBySerial(string $serial)
    {
        return Driftlog::query()->where('serial', $serial)->orderBy('serial')->get();
    }

    /** The same query on Kelpbed, whose own method can make `sealed_at` visible. */
    public function kelpBySerial(string $serial)
    {
        return Kelpbed::query()->where('serial', $serial)->orderBy('serial')->get();
    }

    /** A query ordered by the column Driftlog leaves out. */
    public function driftBySeal()
    {
        return Driftlog::query()->orderBy('sealed_at')->get();
    }
}
