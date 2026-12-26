<?php

namespace App\Http\Controllers;

use App\Models\Flag;
use Illuminate\Http\Request;

class FlagController extends Controller
{
    public function index()
    {
        return Flag::all();
    }

    public function show(Flag $flag)
    {
        return response()->json($flag);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'active' => 'sometimes|boolean', 'maybe' => 'nullable|boolean', 'raw' => 'sometimes|boolean', 'wide' => 'nullable|boolean']);
        $flag = Flag::create($data);

        return response()->json($flag, 201);
    }

    public function cast(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'active' => 'required|boolean', 'maybe' => 'nullable|boolean', 'wide' => 'nullable|boolean']);
        $flag = Flag::create($data);

        return response()->json($flag, 201);
    }

    public function update(Request $request, Flag $flag)
    {
        $data = $request->validate(['name' => 'required|string', 'active' => 'required|boolean', 'maybe' => 'nullable|boolean', 'raw' => 'sometimes|boolean', 'wide' => 'nullable|boolean']);
        $flag->update($data);

        return response()->json($flag);
    }

    public function active()
    {
        return Flag::where('active', true)->get();
    }

    public function idle()
    {
        return Flag::where('active', false)->get();
    }

    public function raw()
    {
        return Flag::where('raw', 2)->get();
    }

    public function sorted()
    {
        return Flag::orderBy('active')->get();
    }
}
