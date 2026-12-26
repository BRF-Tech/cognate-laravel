<?php

namespace App\Http\Controllers;

use App\Models\Birth;
use App\Models\Day;
use Illuminate\Http\Request;

class BirthController extends Controller
{
    public function index()
    {
        return Birth::all();
    }

    public function show(Birth $birth)
    {
        return response()->json($birth);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'day' => 'nullable|date', 'born' => 'sometimes|date']);
        $birth = Birth::create($data);

        return response()->json($birth, 201);
    }

    public function update(Request $request, Birth $birth)
    {
        $data = $request->validate(['name' => 'required|string', 'day' => 'nullable|date', 'born' => 'sometimes|date']);
        $birth->update($data);

        return response()->json($birth);
    }

    public function days()
    {
        return Day::all();
    }

    public function day(Day $day)
    {
        return response()->json(['name' => $day->name]);
    }
}
