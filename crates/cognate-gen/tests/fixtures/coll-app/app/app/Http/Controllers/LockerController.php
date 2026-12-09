<?php

namespace App\Http\Controllers;

use App\Models\Badge;
use App\Models\Locker;
use Illuminate\Http\JsonResponse;

class LockerController
{
    public function perks(string $code): JsonResponse
    {
        $badge = Badge::where('code', $code)->firstOrFail();

        return response()->json(['code' => $badge->code, 'perks' => $badge->perks]);
    }

    public function badge(string $code): JsonResponse
    {
        $badge = Badge::where('code', $code)->firstOrFail();

        return response()->json(['badge' => $badge]);
    }

    public function store(string $code): JsonResponse
    {
        $locker = Locker::create(['code' => $code, 'contents' => ['coat' => 1, 'path' => 'a/b']]);

        return response()->json(['id' => $locker->id], 201);
    }
}
