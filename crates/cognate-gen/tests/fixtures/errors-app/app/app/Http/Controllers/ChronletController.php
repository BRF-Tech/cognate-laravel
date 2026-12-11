<?php

namespace App\Http\Controllers;

use App\Models\Chronlet;
use App\Models\Chronset;
use Illuminate\Http\Request;

/**
 * Each date column of `Chronlet` changed three ways: an attribute and `save()`, `update()`, and
 * `updateOrCreate()`; Eloquent writes only when the value differs from the original in whole
 * seconds (`originalIsEquivalent`), for a date cast it knows. `Chronset`'s columns are changed
 * the same three ways, on a model model:show reported no attributes for.
 */
class ChronletController
{
    public function saveJstamp(Chronlet $chronlet)
    {
        $chronlet->jstamp = now();
        $chronlet->save();

        return ['id' => $chronlet->id];
    }

    public function updateJstamp(Chronlet $chronlet)
    {
        $chronlet->update(['jstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function upsertJstamp()
    {
        $chronlet = Chronlet::updateOrCreate(['label' => 'made'], ['jstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function saveKstamp(Chronlet $chronlet)
    {
        $chronlet->kstamp = now();
        $chronlet->save();

        return ['id' => $chronlet->id];
    }

    public function updateKstamp(Chronlet $chronlet)
    {
        $chronlet->update(['kstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function upsertKstamp()
    {
        $chronlet = Chronlet::updateOrCreate(['label' => 'made'], ['kstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function saveWstamp(Chronlet $chronlet)
    {
        $chronlet->wstamp = now();
        $chronlet->save();

        return ['id' => $chronlet->id];
    }

    public function updateWstamp(Chronlet $chronlet)
    {
        $chronlet->update(['wstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function upsertWstamp()
    {
        $chronlet = Chronlet::updateOrCreate(['label' => 'made'], ['wstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function savePstamp(Chronlet $chronlet)
    {
        $chronlet->pstamp = now();
        $chronlet->save();

        return ['id' => $chronlet->id];
    }

    public function updatePstamp(Chronlet $chronlet)
    {
        $chronlet->update(['pstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function upsertPstamp()
    {
        $chronlet = Chronlet::updateOrCreate(['label' => 'made'], ['pstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function saveFstamp(Chronlet $chronlet)
    {
        $chronlet->fstamp = now();
        $chronlet->save();

        return ['id' => $chronlet->id];
    }

    public function updateFstamp(Chronlet $chronlet)
    {
        $chronlet->update(['fstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function upsertFstamp()
    {
        $chronlet = Chronlet::updateOrCreate(['label' => 'made'], ['fstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function saveTstamp(Chronlet $chronlet)
    {
        $chronlet->tstamp = now();
        $chronlet->save();

        return ['id' => $chronlet->id];
    }

    public function updateTstamp(Chronlet $chronlet)
    {
        $chronlet->update(['tstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function upsertTstamp()
    {
        $chronlet = Chronlet::updateOrCreate(['label' => 'made'], ['tstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function saveVstamp(Chronlet $chronlet)
    {
        $chronlet->vstamp = now();
        $chronlet->save();

        return ['id' => $chronlet->id];
    }

    public function updateVstamp(Chronlet $chronlet)
    {
        $chronlet->update(['vstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function upsertVstamp()
    {
        $chronlet = Chronlet::updateOrCreate(['label' => 'made'], ['vstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function saveQday(Chronlet $chronlet)
    {
        $chronlet->qday = now();
        $chronlet->save();

        return ['id' => $chronlet->id];
    }

    public function updateQday(Chronlet $chronlet)
    {
        $chronlet->update(['qday' => now()]);

        return ['id' => $chronlet->id];
    }

    public function upsertQday()
    {
        $chronlet = Chronlet::updateOrCreate(['label' => 'made'], ['qday' => now()]);

        return ['id' => $chronlet->id];
    }

    public function saveQrate(Chronlet $chronlet)
    {
        $chronlet->qrate = 1.5;
        $chronlet->save();

        return ['id' => $chronlet->id];
    }

    public function updateQrate(Chronlet $chronlet)
    {
        $chronlet->update(['qrate' => 1.5]);

        return ['id' => $chronlet->id];
    }

    public function upsertQrate()
    {
        $chronlet = Chronlet::updateOrCreate(['label' => 'made'], ['qrate' => 1.5]);

        return ['id' => $chronlet->id];
    }

    public function saveCreatedAt(Chronlet $chronlet)
    {
        $chronlet->created_at = now();
        $chronlet->save();

        return ['id' => $chronlet->id];
    }

    public function updateCreatedAt(Chronlet $chronlet)
    {
        $chronlet->update(['created_at' => now()]);

        return ['id' => $chronlet->id];
    }

    public function upsertCreatedAt()
    {
        $chronlet = Chronlet::updateOrCreate(['label' => 'made'], ['created_at' => now()]);

        return ['id' => $chronlet->id];
    }

    public function updateJstampNull(Chronlet $chronlet)
    {
        $chronlet->update(['jstamp' => null]);

        return ['id' => $chronlet->id];
    }

    public function updateJstampText(Request $request, Chronlet $chronlet)
    {
        $chronlet->update(['jstamp' => $request->input('at')]);

        return ['id' => $chronlet->id];
    }

    public function saveJstampText(Request $request, Chronlet $chronlet)
    {
        $chronlet->jstamp = $request->input('at');
        $chronlet->save();

        return ['id' => $chronlet->id];
    }

    public function updateLabelJstamp(Chronlet $chronlet)
    {
        $chronlet->update(['label' => 'a label', 'jstamp' => now()]);

        return ['id' => $chronlet->id];
    }

    public function updateLabelQrate(Chronlet $chronlet)
    {
        $chronlet->update(['label' => 'a label', 'qrate' => 1.5]);

        return ['id' => $chronlet->id];
    }

    public function saveXstamp(Chronset $chronset)
    {
        $chronset->xstamp = now();
        $chronset->save();

        return ['id' => $chronset->id];
    }

    public function updateXstamp(Chronset $chronset)
    {
        $chronset->update(['xstamp' => now()]);

        return ['id' => $chronset->id];
    }

    public function upsertXstamp()
    {
        $chronset = Chronset::updateOrCreate(['label' => 'made'], ['xstamp' => now()]);

        return ['id' => $chronset->id];
    }

    public function saveYstamp(Chronset $chronset)
    {
        $chronset->ystamp = now();
        $chronset->save();

        return ['id' => $chronset->id];
    }

    public function updateYstamp(Chronset $chronset)
    {
        $chronset->update(['ystamp' => now()]);

        return ['id' => $chronset->id];
    }

    public function upsertYstamp()
    {
        $chronset = Chronset::updateOrCreate(['label' => 'made'], ['ystamp' => now()]);

        return ['id' => $chronset->id];
    }

    public function saveZstamp(Chronset $chronset)
    {
        $chronset->zstamp = now();
        $chronset->save();

        return ['id' => $chronset->id];
    }

    public function updateZstamp(Chronset $chronset)
    {
        $chronset->update(['zstamp' => now()]);

        return ['id' => $chronset->id];
    }

    public function upsertZstamp()
    {
        $chronset = Chronset::updateOrCreate(['label' => 'made'], ['zstamp' => now()]);

        return ['id' => $chronset->id];
    }

    public function saveChronsetCreatedAt(Chronset $chronset)
    {
        $chronset->created_at = now();
        $chronset->save();

        return ['id' => $chronset->id];
    }

    public function updateChronsetCreatedAt(Chronset $chronset)
    {
        $chronset->update(['created_at' => now()]);

        return ['id' => $chronset->id];
    }

    public function upsertChronsetCreatedAt()
    {
        $chronset = Chronset::updateOrCreate(['label' => 'made'], ['created_at' => now()]);

        return ['id' => $chronset->id];
    }

    // A filter on the SQLite `float` column `qrate`: Laravel binds PHP's text of the float.

    public function qrateCount()
    {
        return ['count' => Chronlet::query()->where('qrate', 1.5)->count()];
    }
}
