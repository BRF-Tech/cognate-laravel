<?php

namespace App\Http\Controllers;

use App\Models\Quiet;
use App\Models\Raw;
use App\Models\Stamp;
use Illuminate\Http\Request;

class StampController extends Controller
{
    public function index()
    {
        return Stamp::all();
    }

    public function show(Stamp $stamp)
    {
        return response()->json($stamp);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'expires_at' => 'nullable|date', 'needed_at' => 'sometimes|date', 'starts_on' => 'nullable|date', 'exact_at' => 'nullable|date', 'exact_on' => 'nullable|date', 'body' => 'nullable|string', 'small' => 'nullable|string', 'big' => 'nullable|string']);
        $stamp = Stamp::create($data);

        return response()->json($stamp, 201);
    }

    public function update(Request $request, Stamp $stamp)
    {
        $data = $request->validate(['name' => 'required|string', 'expires_at' => 'nullable|date', 'needed_at' => 'sometimes|date', 'starts_on' => 'nullable|date', 'exact_at' => 'nullable|date', 'exact_on' => 'nullable|date', 'body' => 'nullable|string', 'small' => 'nullable|string', 'big' => 'nullable|string']);
        $stamp->update($data);

        return response()->json($stamp);
    }

    public function now(Stamp $stamp)
    {
        $stamp->update(['expires_at' => now(), 'starts_on' => now(), 'exact_at' => now(), 'exact_on' => now()]);

        return response()->json(['id' => $stamp->id]);
    }

    public function raws()
    {
        return Raw::all();
    }

    public function raw(Raw $raw)
    {
        return response()->json(['name' => $raw->name]);
    }

    public function quiets()
    {
        return Quiet::all();
    }

    public function rename(Request $request, Quiet $quiet)
    {
        $data = $request->validate(['name' => 'required|string']);
        $quiet->update($data);

        return response()->json($quiet);
    }
}
