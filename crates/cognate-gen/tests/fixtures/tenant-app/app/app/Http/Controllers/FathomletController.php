<?php

namespace App\Http\Controllers;

use App\Models\Fathomdeck;
use App\Models\Fathomlet;

/**
 * Behaviour PHP changed between minor versions: PostgreSQL float columns without a cast, which PHP's
 * PDO fetches as text before PHP 8.4 and as a float from 8.4, and mb_strtolower(), which lowercases
 * a word-final capital sigma to final sigma from PHP 8.3. Each is generated only where the app's
 * PHP range (composer.json `require.php`) settles it; writes, filters and null tests never depend
 * on it, and neither does mb_strtoupper().
 */
class FathomletController
{
    public function show(int $id)
    {
        return Fathomlet::findOrFail($id);
    }

    public function readDouble(int $id)
    {
        $row = Fathomlet::findOrFail($id);

        return ['value' => $row->fdouble];
    }

    public function readReal(int $id)
    {
        $row = Fathomlet::findOrFail($id);

        return ['value' => $row->freal];
    }

    public function readCast(int $id)
    {
        $row = Fathomlet::findOrFail($id);

        return ['value' => $row->fcast];
    }

    public function doubleSet(int $id)
    {
        $row = Fathomlet::findOrFail($id);

        return ['set' => $row->fdouble !== null];
    }

    public function pluck()
    {
        return Fathomlet::query()->pluck('fdouble');
    }

    public function columns()
    {
        return Fathomlet::query()->get(['id', 'fdouble']);
    }

    public function columnsCast()
    {
        return Fathomlet::query()->get(['id', 'fcast']);
    }

    public function store()
    {
        Fathomlet::create(['fname' => 'made', 'fdouble' => 1.5]);

        return ['made' => true];
    }

    public function since()
    {
        return ['count' => Fathomlet::query()->where('fdouble', 1.5)->count()];
    }

    public function deckDouble(int $id)
    {
        $row = Fathomdeck::findOrFail($id);

        return ['value' => $row->ddouble];
    }

    public function deckCast(int $id)
    {
        $row = Fathomdeck::findOrFail($id);

        return ['value' => $row->dcast];
    }

    public function lower()
    {
        return ['lower' => mb_strtolower('ΟΔΟΣ')];
    }

    public function upper()
    {
        return ['upper' => mb_strtoupper('οδος')];
    }
}
