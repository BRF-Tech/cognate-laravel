<?php

namespace App\Http\Controllers;

use App\Jobs\MarkParcel;
use App\Models\Parcel;
use Illuminate\Http\JsonResponse;

class ParcelController
{
    public function send(Parcel $parcel): JsonResponse
    {
        MarkParcel::dispatch($parcel->id);

        return response()->json(['sent' => $parcel->id]);
    }
}
