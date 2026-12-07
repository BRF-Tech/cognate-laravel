<?php

namespace App\Http\Controllers;

use App\Models\Bed;
use App\Models\Tray;
use Illuminate\Http\JsonResponse;

class BedController
{
    /** How many beds there are, and the heated ones' count, as the greenhouse panel shows. */
    public function summary(): JsonResponse
    {
        $heated = Bed::query()->where('heated', true)->count();
        $busy = Tray::query()->where('state', 'busy')->sharedLock()->exists();

        return response()->json(['beds' => Bed::count(), 'heated' => $heated, 'busy' => $busy]);
    }
}
