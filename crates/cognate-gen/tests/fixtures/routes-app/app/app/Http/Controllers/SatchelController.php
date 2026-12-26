<?php

namespace App\Http\Controllers;

use App\Http\Resources\SatchelTagResource;
use App\Models\Pannier;
use App\Models\Satchel;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

class SatchelController
{
    public function store(Request $request): JsonResponse
    {
        $data = $request->validate(['label' => 'required|string', 'note' => 'nullable|string', 'depot_id' => 'nullable|integer', 'clasp' => 'required|string']);
        $satchel = Satchel::create($data);

        return response()->json($satchel, 201);
    }

    public function open(Request $request): JsonResponse
    {
        $data = $request->validate(['label' => 'required|string', 'note' => 'nullable|string', 'depot_id' => 'nullable|integer']);
        $satchel = Satchel::create($data);

        return response()->json($satchel, 201);
    }

    public function wear(Request $request): JsonResponse
    {
        $data = $request->validate(['label' => 'required|string', 'note' => 'nullable|string', 'depot_id' => 'nullable|integer', 'clasp' => 'required|string']);
        $pannier = Pannier::create($data);

        return response()->json($pannier, 201);
    }

    public function change(Request $request, Satchel $satchel): JsonResponse
    {
        $data = $request->validate(['label' => 'required|string', 'note' => 'nullable|string', 'depot_id' => 'nullable|integer', 'clasp' => 'required|string']);
        $satchel->update($data);

        return response()->json($satchel);
    }

    public function swap(Request $request, Pannier $pannier): JsonResponse
    {
        $data = $request->validate(['label' => 'required|string', 'note' => 'nullable|string', 'depot_id' => 'nullable|integer', 'clasp' => 'required|string']);
        $pannier->update($data);

        return response()->json($pannier);
    }

    public function send(Request $request): JsonResponse
    {
        $data = $request->validate(['label' => 'required|string', 'note' => 'nullable|string', 'depot_id' => 'nullable|integer', 'clasp' => 'required|string']);
        $satchel = Satchel::create($data);

        return response()->json($satchel->load('origin'));
    }

    public function carry(Request $request): JsonResponse
    {
        $data = $request->validate(['label' => 'required|string', 'note' => 'nullable|string', 'depot_id' => 'nullable|integer', 'clasp' => 'required|string']);
        $satchel = Satchel::create($data);

        return response()->json($satchel->load('depot'));
    }

    public function strap(Request $request, Pannier $pannier): JsonResponse
    {
        $data = $request->validate(['label' => 'required|string', 'note' => 'nullable|string', 'depot_id' => 'nullable|integer', 'clasp' => 'required|string']);
        $pannier->update($data);

        return response()->json($pannier->load('depot'));
    }

    public function tag(Request $request): SatchelTagResource
    {
        $satchel = Satchel::create($request->validate(['label' => 'required|string', 'note' => 'nullable|string', 'depot_id' => 'nullable|integer', 'clasp' => 'required|string']));

        return new SatchelTagResource($satchel);
    }

    public function retag(Request $request, Satchel $satchel): SatchelTagResource
    {
        $satchel->update($request->validate(['label' => 'required|string', 'note' => 'nullable|string', 'depot_id' => 'nullable|integer', 'clasp' => 'required|string']));

        return new SatchelTagResource($satchel);
    }
}
