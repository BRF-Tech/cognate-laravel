<?php

namespace App\Http\Controllers;

use App\Enums\ParcelState;
use App\Models\Depot;
use App\Models\Parcel;
use Illuminate\Http\Request;

class ParcelCountController
{
    public function all()
    {
        return response()->json([
            'depots' => Depot::count(),
            'parcels' => Parcel::count(),
            'case' => Parcel::where('state', ParcelState::OnTheWay)->count(),
            'text' => Parcel::where('state', 'on the way')->count(),
            'not' => Parcel::where('state', '!=', ParcelState::OnTheWay)->count(),
            'trashed' => Parcel::onlyTrashed()->count(),
            'every' => Parcel::withTrashed()->count(),
            'limited' => Parcel::orderBy('id')->limit(2)->count(),
            'latest' => Parcel::latest()->count(),
        ]);
    }

    public function scoped()
    {
        return response()->json([
            'received' => Parcel::received()->count(),
            'heavy' => Parcel::query()->heavy()->count(),
            'both' => Parcel::received()->heavy()->count(),
            'urgent' => Parcel::urgent()->count(),
            'light' => Parcel::light()->count(),
            'kept' => Parcel::withTrashed()->received()->count(),
            'thrown' => Parcel::received()->onlyTrashed()->count(),
            'any' => Parcel::received()->heavy()->exists(),
        ]);
    }

    public function chosen(Request $request)
    {
        $grams = 100;

        return response()->json([
            'over' => Parcel::over()->count(),
            'more' => Parcel::over(1000)->count(),
            'way' => Parcel::inState(ParcelState::OnTheWay)->count(),
            'near' => Parcel::near($grams, 1)->count(),
            'mine' => Parcel::query()->near($grams, $request->integer('above'))->count(),
            'both' => Parcel::over(50)->near($grams, 1)->inState(ParcelState::Received)->count(),
            'above' => Parcel::above($request->integer('above'))->count(),
            'loose' => Parcel::loose($grams)->count(),
            'after' => Parcel::received()->loose($grams)->count(),
            'before' => Parcel::loose($grams)->received()->count(),
            'thrown' => Parcel::onlyTrashed()->loose($grams)->count(),
            'every' => Parcel::withTrashed()->received()->loose($grams)->count(),
        ]);
    }

    public function odd()
    {
        $tangled = Parcel::tangled()->count();
        $else = Parcel::received()->else()->count();

        return response()->json(['tangled' => $tangled, 'else' => $else, 'odd' => Parcel::odd(true)->count()]);
    }

    public function depot(Depot $depot)
    {
        return response()->json([
            'parcels' => $depot->parcels()->count(),
            'received' => $depot->parcels()->received()->count(),
            'light' => $depot->parcels()->where('grams', '>', 0)->light()->count(),
            'trashed' => $depot->parcels()->onlyTrashed()->count(),
            'latest' => $depot->parcels()->latest()->count(),
            'loose' => $depot->parcels()->loose(100)->count(),
        ]);
    }

    public function loaded(Depot $depot)
    {
        return response()->json(['parcels' => $depot->parcels->count(), 'helper' => count($depot->parcels)]);
    }

    public function listed()
    {
        $parcels = Parcel::received()->orderBy('id')->get();
        $heavy = Parcel::heavy()->light()->get();

        return response()->json(['received' => $parcels->count(), 'helper' => count($parcels), 'none' => $heavy->count()]);
    }
}
