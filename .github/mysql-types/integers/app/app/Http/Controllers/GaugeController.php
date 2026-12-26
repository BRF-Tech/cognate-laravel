<?php

namespace App\Http\Controllers;

use App\Models\Gauge;
use Illuminate\Http\Request;

class GaugeController extends Controller
{
    public function index()
    {
        return Gauge::all();
    }

    public function show(Gauge $gauge)
    {
        return response()->json($gauge);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['kind' => 'required|string', 'ti' => 'nullable|integer', 'tu' => 'nullable|integer', 'si' => 'nullable|integer', 'su' => 'nullable|integer', 'mi' => 'nullable|integer', 'mu' => 'nullable|integer', 'i' => 'nullable|integer', 'iu' => 'nullable|integer', 'b' => 'nullable|integer', 'bu' => 'nullable|integer']);
        $gauge = Gauge::create($data);

        return response()->json($gauge, 201);
    }

    public function update(Request $request, Gauge $gauge)
    {
        $data = $request->validate(['kind' => 'required|string', 'ti' => 'nullable|integer', 'tu' => 'nullable|integer', 'si' => 'nullable|integer', 'su' => 'nullable|integer', 'mi' => 'nullable|integer', 'mu' => 'nullable|integer', 'i' => 'nullable|integer', 'iu' => 'nullable|integer', 'b' => 'nullable|integer', 'bu' => 'nullable|integer']);
        $gauge->update($data);

        return response()->json($gauge);
    }

    public function sorted()
    {
        return Gauge::orderBy('i')->get();
    }

    public function equal()
    {
        return Gauge::where('tu', 255)->get();
    }

    public function below()
    {
        return Gauge::where('b', '<', 0)->get();
    }

    public function negative()
    {
        return Gauge::where('bu', -1)->get();
    }

    public function other()
    {
        return Gauge::where('i', '!=', 5)->get();
    }

    public function first()
    {
        return response()->json(Gauge::where('iu', '>=', 4294967295)->first());
    }

    public function up(Gauge $gauge)
    {
        $gauge->increment('tu');

        return response()->json($gauge);
    }

    public function down(Gauge $gauge)
    {
        $gauge->decrement('iu', 2);

        return response()->json($gauge);
    }

    public function more(Gauge $gauge)
    {
        $gauge->increment('b', 5);

        return response()->json($gauge);
    }

    public function total()
    {
        return response()->json(Gauge::sum('i'));
    }

    public function set(Request $request, Gauge $gauge)
    {
        $gauge->iu = $request->input('n');
        $gauge->save();

        return response()->json(['id' => $gauge->id]);
    }
}
