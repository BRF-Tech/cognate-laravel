<?php

namespace App\Http\Controllers;

use App\Models\KeyOwner;
use Illuminate\Http\JsonResponse;

/** Relations between central models: PHP reads them on the central connection, in a tenant too. */
class KeyOwnerController
{
    public function tenant(int $id): JsonResponse
    {
        $key = KeyOwner::find($id);
        abort_if($key === null, 404);

        return response()->json(['tenant' => $key->tenant?->id]);
    }

    public function keys(int $id): JsonResponse
    {
        $key = KeyOwner::find($id);
        abort_if($key === null, 404);

        return response()->json(['keys' => $key->keys()->count()]);
    }

    public function index(): JsonResponse
    {
        $keys = KeyOwner::with('tenant')->orderBy('id')->get();

        return response()->json(['keys' => $keys->map(fn (KeyOwner $k): array => ['id' => $k->id, 'tenant' => $k->tenant?->id])]);
    }
}
