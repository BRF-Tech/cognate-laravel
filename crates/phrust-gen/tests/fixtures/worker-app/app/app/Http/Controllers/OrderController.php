<?php

namespace App\Http\Controllers;

use App\Services\OrderStats;
use Illuminate\Http\JsonResponse;

class OrderController
{
    public function open(OrderStats $stats): JsonResponse
    {
        return response()->json(['open' => $stats->countOpen()]);
    }
}
