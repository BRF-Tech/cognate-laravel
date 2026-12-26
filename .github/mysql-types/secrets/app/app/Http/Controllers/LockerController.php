<?php

namespace App\Http\Controllers;

use App\Models\Locker;
use Illuminate\Http\Request;

class LockerController extends Controller
{
    public function index()
    {
        return Locker::all();
    }

    public function show(Locker $locker)
    {
        return response()->json($locker);
    }

    public function open(Locker $locker)
    {
        return response()->json(['name' => $locker->name, 'token' => $locker->token, 'uses' => $locker->uses, 'code' => $locker->code]);
    }

    public function store(Request $request)
    {
        $data = $request->validate(['name' => 'required|string', 'token' => 'nullable|string', 'uses' => 'sometimes|integer', 'code' => 'nullable|string']);
        $locker = Locker::create($data);

        return response()->json(['id' => $locker->id, 'name' => $locker->name], 201);
    }

    public function update(Request $request, Locker $locker)
    {
        $data = $request->validate(['name' => 'required|string', 'token' => 'nullable|string', 'uses' => 'sometimes|integer', 'code' => 'nullable|string']);
        $locker->update($data);

        return response()->json($locker);
    }

    public function rename(Request $request, Locker $locker)
    {
        $data = $request->validate(['name' => 'required|string']);
        $locker->update($data);

        return response()->json($locker);
    }
}
