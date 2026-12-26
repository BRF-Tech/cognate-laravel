<?php

namespace App\Http\Controllers;

use App\Models\Letter;
use Illuminate\Http\Request;

class LetterController extends Controller
{
    public function index()
    {
        return Letter::all();
    }

    public function show(Letter $letter)
    {
        return response()->json($letter);
    }

    public function open(Letter $letter)
    {
        return response()->json(['name' => $letter->name, 'body' => $letter->body]);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'body' => 'required|string']);
        $letter = Letter::create($data);

        return response()->json(['id' => $letter->id, 'name' => $letter->name], 201);
    }

    public function update(Request $request, Letter $letter)
    {
        $data = $request->validate(['name' => 'required|string', 'body' => 'required|string']);
        $letter->update($data);

        return response()->json($letter);
    }
}
