<?php

namespace App\Http\Controllers;

use App\Models\Birth;
use App\Models\Price;
use App\Models\Sounding;

/** Some columns of the rows: each value is the one the whole model shows. */
class PartController extends Controller
{
    public function soundingPart()
    {
        return response()->json(Sounding::get(['id', 'name', 'percent', 'plain', 'dbl', 'four', 'fourcast']));
    }

    public function soundingEach()
    {
        return response()->json([
            'id' => Sounding::pluck('id'),
            'name' => Sounding::pluck('name'),
            'percent' => Sounding::pluck('percent'),
            'plain' => Sounding::pluck('plain'),
            'dbl' => Sounding::pluck('dbl'),
            'four' => Sounding::pluck('four'),
            'fourcast' => Sounding::pluck('fourcast'),
        ]);
    }

    // A statement with a bound value gives a float as its bits, one without as its text.
    public function soundingBound()
    {
        return response()->json(Sounding::where('id', '>', 0)->orderBy('id')->get(['id', 'four', 'fourcast']));
    }

    public function soundingList()
    {
        return response()->json(Sounding::where('id', '>', 0)->orderBy('id')->pluck('four'));
    }

    public function soundingOne()
    {
        return response()->json(['dbl' => Sounding::where('id', '!=', 'x')->value('dbl'), 'four' => Sounding::where('id', '!=', 'x')->value('four'), 'fourcast' => Sounding::where('id', '!=', 'x')->value('fourcast')]);
    }

    public function soundingFirst()
    {
        return response()->json(Sounding::orderBy('id')->first(['dbl', 'four', 'fourcast']));
    }

    public function pricePart()
    {
        return response()->json(Price::get(['id', 'name', 'raw', 'fixed', 'big']));
    }

    public function priceEach()
    {
        return response()->json([
            'id' => Price::pluck('id'),
            'name' => Price::pluck('name'),
            'raw' => Price::pluck('raw'),
            'fixed' => Price::pluck('fixed'),
            'big' => Price::pluck('big'),
        ]);
    }

    public function priceOne()
    {
        return response()->json(['raw' => Price::where('id', '!=', 'x')->value('raw'), 'fixed' => Price::where('id', '!=', 'x')->value('fixed'), 'big' => Price::where('id', '!=', 'x')->value('big')]);
    }

    public function priceFirst()
    {
        return response()->json(Price::orderBy('id')->first(['raw', 'fixed', 'big']));
    }

    public function birthPart()
    {
        return response()->json(Birth::get(['id', 'name', 'day', 'born']));
    }

    public function birthEach()
    {
        return response()->json([
            'id' => Birth::pluck('id'),
            'name' => Birth::pluck('name'),
            'day' => Birth::pluck('day'),
            'born' => Birth::pluck('born'),
        ]);
    }

    public function birthBound()
    {
        return response()->json(Birth::where('id', '>', 0)->orderBy('id')->get(['born']));
    }

    public function birthList()
    {
        return response()->json(Birth::orderBy('id')->pluck('born'));
    }

    public function birthOne()
    {
        return response()->json(['name' => Birth::where('id', '!=', 'x')->value('name'), 'day' => Birth::where('id', '!=', 'x')->value('day'), 'born' => Birth::where('id', '!=', 'x')->value('born')]);
    }

    public function birthFirst()
    {
        return response()->json(Birth::orderBy('id')->first(['name', 'day', 'born']));
    }
}
