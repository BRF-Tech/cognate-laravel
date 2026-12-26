<?php

namespace App\Http\Controllers;

use App\Models\Mooring;
use Illuminate\Http\Request;

class MooringController extends Controller
{
    public function index()
    {
        return Mooring::all();
    }

    public function show(Mooring $mooring)
    {
        return response()->json($mooring);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'other' => 'nullable|string']);
        $mooring = Mooring::create($data);

        return response()->json($mooring, 201);
    }

    public function update(Request $request, Mooring $mooring)
    {
        $data = $request->validate(['name' => 'required|string', 'other' => 'nullable|string']);
        $mooring->update($data);

        return response()->json($mooring);
    }
}
