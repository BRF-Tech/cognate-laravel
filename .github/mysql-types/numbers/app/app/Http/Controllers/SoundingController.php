<?php

namespace App\Http\Controllers;

use App\Models\Sounding;
use Illuminate\Http\Request;

class SoundingController extends Controller
{
    public function index()
    {
        return Sounding::all();
    }

    public function show(Sounding $sounding)
    {
        return response()->json($sounding);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'percent' => 'nullable|numeric', 'plain' => 'sometimes|numeric', 'dbl' => 'nullable|numeric', 'four' => 'nullable|numeric', 'fourcast' => 'nullable|numeric']);
        $sounding = Sounding::create($data);

        return response()->json($sounding, 201);
    }

    public function update(Request $request, Sounding $sounding)
    {
        $data = $request->validate(['name' => 'required|string', 'percent' => 'nullable|numeric', 'plain' => 'sometimes|numeric', 'dbl' => 'nullable|numeric', 'four' => 'nullable|numeric', 'fourcast' => 'nullable|numeric']);
        $sounding->update($data);

        return response()->json($sounding);
    }

    public function percent(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'percent' => 'required|numeric']);
        $sounding = Sounding::create(['name' => $data['name'], 'percent' => (float) $data['percent']]);

        return response()->json($sounding, 201);
    }

    public function set(Request $request, Sounding $sounding)
    {
        $sounding->percent = $request->float('n');
        $sounding->dbl = $request->float('n');
        $sounding->four = $request->float('n');
        $sounding->save();

        return response()->json($sounding);
    }

    public function twice(Sounding $sounding)
    {
        return response()->json(['twice' => $sounding->percent * 2, 'none' => $sounding->percent === null, 'four' => $sounding->fourcast]);
    }
}
