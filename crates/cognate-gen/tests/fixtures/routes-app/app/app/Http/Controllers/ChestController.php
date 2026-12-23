<?php

namespace App\Http\Controllers;

use App\Enums\Rig;
use App\Models\Barge;
use App\Models\Chest;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;

class ChestController
{
    public function store(Request $request): JsonResponse
    {
        $data = $request->validate([
            'name' => 'required|string|max:20|unique:chests',
            'barge_id' => ['required', 'integer', 'exists:barges,id'],
            'rig' => ['nullable', Rule::enum(Rig::class)],
            'barges' => 'array',
            'barges.*' => 'integer|exists:barges,id',
        ]);

        return response()->json($data);
    }

    public function update(Request $request, Chest $chest): string
    {
        $data = $request->validate([
            'name' => 'required|string|unique:chests,name,'.$chest->id,
        ]);

        return 'chest='.$chest->id.' name='.$data['name'];
    }

    public function move(Request $request, Chest $chest): string
    {
        $data = $request->validate([
            'name' => ['required', 'string', Rule::unique('chests')->ignore($chest)],
            'barge' => ['required', 'integer', Rule::exists(Barge::class, 'id')],
        ]);

        return 'chest='.$chest->id.' name='.$data['name'];
    }
}
