<?php

namespace App\Http\Controllers;

use App\Models\Small;
use Illuminate\Http\Request;

class SmallController extends Controller
{
    public function show(Small $small)
    {
        return response()->json($small);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'part_id' => 'required|integer']);
        $small = Small::create($data);

        return response()->json($small, 201);
    }

    public function destroy(Small $small)
    {
        $small->delete();

        return response()->noContent();
    }
}
