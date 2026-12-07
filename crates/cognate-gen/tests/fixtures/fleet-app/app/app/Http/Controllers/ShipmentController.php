<?php

namespace App\Http\Controllers;

use App\Shipping\ShippingDesk;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

class ShipmentController
{
    public function __construct(private readonly ShippingDesk $desk) {}

    public function quote(Request $request, string $tariff): JsonResponse
    {
        $grams = max(1, $request->integer('grams', 250));
        $zone = mb_substr(trim((string) $request->input('zone', 'metro')), 0, 8);

        return response()->json($this->desk->quote($tariff, $zone, $grams));
    }
}
