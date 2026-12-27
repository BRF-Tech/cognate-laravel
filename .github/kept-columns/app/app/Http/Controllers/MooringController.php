<?php

namespace App\Http\Controllers;

use App\Models\Lantern;
use App\Models\Mooring;
use App\Models\Rope;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;

// How many rows a mass write says it wrote: its own, not a trigger's or a foreign key's.
class MooringController extends Controller
{
    public function gone(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);

        return response()->json(['gone' => Mooring::query()->where('name', $data['name'])->delete()]);
    }

    public function ropes(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);
        $count = Rope::query()->where('name', $data['name'])->update(['name' => 'new']);

        return response()->json(['ropes' => $count]);
    }

    // Two writes of one transaction, each with its own number.
    public function both(Request $request)
    {
        $data = $request->validate(['name' => 'required|string']);
        $counts = DB::transaction(function () use ($data) {
            $lit = Lantern::query()->where('name', $data['name'])->update(['name' => 'new']);
            $gone = Mooring::query()->where('name', $data['name'])->delete();

            return ['lit' => $lit, 'gone' => $gone];
        });

        return response()->json($counts);
    }
}
