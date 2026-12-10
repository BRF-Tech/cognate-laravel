<?php

namespace App\Http\Controllers;

use App\Models\Chronlet;
use App\Models\Hidelet;
use App\Models\Timelet;
use Illuminate\Http\Request;

/**
 * A time column without a date cast keeps what it is given: PHP binds text as it is (SQLite
 * stores it, PostgreSQL parses it), and the attribute, its JSON and pluck() show the text as
 * stored. Text is written where php/tests/fixtures/time-writes.json proves the bytes; every use
 * of the value answers 501; a handler that never touches the column is translated.
 */
class TimeletController
{
    public function storeText(Request $request)
    {
        Timelet::create(['label' => 'made', 'ustamp' => $request->input('at')]);

        return ['made' => true];
    }

    public function storeLiteral()
    {
        Timelet::create(['label' => 'made', 'ustamp' => '2026-01-02 03:04:05']);

        return ['made' => true];
    }

    public function storeNow()
    {
        Timelet::create(['label' => 'made', 'ustamp' => now()]);

        return ['made' => true];
    }

    public function storeRstamp(Request $request)
    {
        Timelet::create(['label' => 'made', 'rstamp' => $request->input('at')]);

        return ['made' => true];
    }

    public function storeMstamp(Request $request)
    {
        Timelet::create(['label' => 'made', 'mstamp' => $request->input('at')]);

        return ['made' => true];
    }

    public function storeShown(Request $request)
    {
        return Timelet::create(['label' => 'made', 'ustamp' => $request->input('at')]);
    }

    public function show(Timelet $timelet)
    {
        return $timelet;
    }

    public function label(Timelet $timelet)
    {
        return ['label' => $timelet->label];
    }

    public function stamp(Timelet $timelet)
    {
        return ['at' => $timelet->ustamp];
    }

    public function stampSet(Timelet $timelet)
    {
        return ['set' => $timelet->ustamp !== null];
    }

    public function pluck()
    {
        return Timelet::query()->pluck('ustamp');
    }

    public function columns()
    {
        return Timelet::query()->get(['id', 'ustamp']);
    }

    public function since()
    {
        return ['count' => Timelet::query()->where('ustamp', '2026-01-02')->count()];
    }

    public function sinceGiven(string $at)
    {
        return ['count' => Timelet::query()->where('ustamp', $at)->count()];
    }

    public function hidden(Hidelet $hidelet)
    {
        return $hidelet;
    }

    public function chronletTstamp(Chronlet $chronlet)
    {
        return ['at' => $chronlet->tstamp];
    }

    public function storeDay(Request $request)
    {
        Timelet::create(['label' => 'made', 'udate' => $request->input('on')]);

        return ['made' => true];
    }

    public function day(Timelet $timelet)
    {
        return ['on' => $timelet->udate];
    }

    public function daySince()
    {
        return ['count' => Timelet::query()->where('udate', '2026-01-02')->count()];
    }
}
