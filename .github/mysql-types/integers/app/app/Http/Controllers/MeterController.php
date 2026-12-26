<?php

namespace App\Http\Controllers;

use App\Models\Meter;
use Illuminate\Http\Request;

class MeterController extends Controller
{
    public function index()
    {
        return Meter::all();
    }

    public function show(Meter $meter)
    {
        return response()->json($meter);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['kind' => 'required|string', 'ti' => 'nullable|integer', 'tu' => 'nullable|integer', 'si' => 'nullable|integer', 'su' => 'nullable|integer', 'mi' => 'nullable|integer', 'mu' => 'nullable|integer', 'i' => 'nullable|integer', 'iu' => 'nullable|integer', 'b' => 'nullable|integer', 'bu' => 'nullable|integer']);
        $meter = Meter::create($data);

        return response()->json($meter, 201);
    }

    public function update(Request $request, Meter $meter)
    {
        $data = $request->validate(['kind' => 'required|string', 'ti' => 'nullable|integer', 'tu' => 'nullable|integer', 'si' => 'nullable|integer', 'su' => 'nullable|integer', 'mi' => 'nullable|integer', 'mu' => 'nullable|integer', 'i' => 'nullable|integer', 'iu' => 'nullable|integer', 'b' => 'nullable|integer', 'bu' => 'nullable|integer']);
        $meter->update($data);

        return response()->json($meter);
    }

    public function sorted()
    {
        return Meter::orderBy('i')->get();
    }

    public function equal()
    {
        return Meter::where('tu', 255)->get();
    }

    public function below()
    {
        return Meter::where('b', '<', 0)->get();
    }

    public function negative()
    {
        return Meter::where('bu', -1)->get();
    }

    public function other()
    {
        return Meter::where('i', '!=', 5)->get();
    }

    public function first()
    {
        return response()->json(Meter::where('iu', '>=', 4294967295)->first());
    }

    public function up(Meter $meter)
    {
        $meter->increment('tu');

        return response()->json($meter);
    }

    public function down(Meter $meter)
    {
        $meter->decrement('iu', 2);

        return response()->json($meter);
    }

    public function more(Meter $meter)
    {
        $meter->increment('b', 5);

        return response()->json($meter);
    }

    public function total()
    {
        return response()->json(Meter::sum('i'));
    }

    public function set(Request $request, Meter $meter)
    {
        $meter->iu = $request->input('n');
        $meter->save();

        return response()->json(['id' => $meter->id]);
    }
}
