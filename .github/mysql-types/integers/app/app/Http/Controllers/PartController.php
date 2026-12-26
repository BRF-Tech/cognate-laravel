<?php

namespace App\Http\Controllers;

use App\Models\Flag;
use App\Models\Gauge;
use App\Models\Meter;
use App\Models\Small;

/** Some columns of the rows: each value is the one the whole model shows. */
class PartController extends Controller
{
    public function flagPart()
    {
        return response()->json(Flag::get(['id', 'name', 'active', 'maybe', 'raw', 'wide', 'created_at']));
    }

    public function flagEach()
    {
        return response()->json([
            'id' => Flag::pluck('id'),
            'name' => Flag::pluck('name'),
            'active' => Flag::pluck('active'),
            'maybe' => Flag::pluck('maybe'),
            'raw' => Flag::pluck('raw'),
            'wide' => Flag::pluck('wide'),
            'created_at' => Flag::pluck('created_at'),
        ]);
    }

    public function flagOne()
    {
        return response()->json(['raw' => Flag::where('id', '!=', 'x')->value('raw'), 'wide' => Flag::where('id', '!=', 'x')->value('wide'), 'created_at' => Flag::where('id', '!=', 'x')->value('created_at')]);
    }

    public function flagFirst()
    {
        return response()->json(Flag::orderBy('id')->first(['raw', 'wide', 'created_at']));
    }

    public function gaugePart()
    {
        return response()->json(Gauge::get(['kind', 'ti', 'tu', 'si', 'su', 'mi', 'mu', 'i', 'iu', 'b']));
    }

    public function gaugeEach()
    {
        return response()->json([
            'kind' => Gauge::pluck('kind'),
            'ti' => Gauge::pluck('ti'),
            'tu' => Gauge::pluck('tu'),
            'si' => Gauge::pluck('si'),
            'su' => Gauge::pluck('su'),
            'mi' => Gauge::pluck('mi'),
            'mu' => Gauge::pluck('mu'),
            'i' => Gauge::pluck('i'),
            'iu' => Gauge::pluck('iu'),
            'b' => Gauge::pluck('b'),
        ]);
    }

    public function gaugeOne()
    {
        return response()->json(['i' => Gauge::where('kind', '!=', 'x')->value('i'), 'iu' => Gauge::where('kind', '!=', 'x')->value('iu'), 'b' => Gauge::where('kind', '!=', 'x')->value('b')]);
    }

    public function gaugeFirst()
    {
        return response()->json(Gauge::orderBy('kind')->first(['i', 'iu', 'b']));
    }

    public function meterPart()
    {
        return response()->json(Meter::get(['kind', 'ti', 'tu', 'si', 'su', 'mi', 'mu', 'i', 'iu', 'b']));
    }

    public function meterEach()
    {
        return response()->json([
            'kind' => Meter::pluck('kind'),
            'ti' => Meter::pluck('ti'),
            'tu' => Meter::pluck('tu'),
            'si' => Meter::pluck('si'),
            'su' => Meter::pluck('su'),
            'mi' => Meter::pluck('mi'),
            'mu' => Meter::pluck('mu'),
            'i' => Meter::pluck('i'),
            'iu' => Meter::pluck('iu'),
            'b' => Meter::pluck('b'),
        ]);
    }

    public function meterOne()
    {
        return response()->json(['i' => Meter::where('kind', '!=', 'x')->value('i'), 'iu' => Meter::where('kind', '!=', 'x')->value('iu'), 'b' => Meter::where('kind', '!=', 'x')->value('b')]);
    }

    public function meterFirst()
    {
        return response()->json(Meter::orderBy('kind')->first(['i', 'iu', 'b']));
    }

    public function smallPart()
    {
        return response()->json(Small::get(['id', 'name', 'stock', 'part_id']));
    }

    public function smallEach()
    {
        return response()->json([
            'id' => Small::pluck('id'),
            'name' => Small::pluck('name'),
            'stock' => Small::pluck('stock'),
            'part_id' => Small::pluck('part_id'),
        ]);
    }

    public function smallOne()
    {
        return response()->json(['name' => Small::where('id', '!=', 'x')->value('name'), 'stock' => Small::where('id', '!=', 'x')->value('stock'), 'part_id' => Small::where('id', '!=', 'x')->value('part_id')]);
    }

    public function smallFirst()
    {
        return response()->json(Small::orderBy('id')->first(['name', 'stock', 'part_id']));
    }
}
