<?php

namespace App\Http\Controllers;

use App\Models\Lantern;
use Illuminate\Http\Request;

class LanternController extends Controller
{
    public function index()
    {
        return Lantern::all();
    }

    public function update(Request $request, Lantern $lantern)
    {
        $data = $request->validate(['name' => 'required|string', 'active' => 'sometimes|boolean', 'spare' => 'nullable|boolean', 'payload' => 'nullable|array', 'lit_at' => 'nullable|date']);
        $lantern->update($data);

        return response()->json($lantern);
    }

    public function whole(Request $request, Lantern $lantern)
    {
        $data = $request->validate(['name' => 'required|string', 'active' => 'required|boolean', 'lit_at' => 'required|date']);
        $lantern->update($data);

        return response()->json($lantern);
    }

    public function set(Request $request, Lantern $lantern)
    {
        $lantern->name = $request->string('name')->toString();
        $lantern->active = $request->boolean('active');
        $lantern->save();

        return response()->json($lantern);
    }

    public function named(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'active' => 'required|boolean']);
        $lantern = Lantern::updateOrCreate(['name' => $data['name']], ['active' => $data['active'], 'spare' => true]);

        return response()->json($lantern);
    }
}
