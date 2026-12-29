<?php

namespace App\Http\Controllers;

use App\Jobs\MarkLabel;
use App\Jobs\MarkLate;
use App\Jobs\MarkParcel;
use App\Models\Parcel;
use Illuminate\Http\JsonResponse;

class ParcelController
{
    public function show(Parcel $parcel): JsonResponse
    {
        return response()->json(['parcel' => $parcel->id]);
    }

    public function send(Parcel $parcel): JsonResponse
    {
        MarkParcel::dispatch($parcel->id);

        return response()->json(['sent' => $parcel->id]);
    }

    public function label(Parcel $parcel, string $label): JsonResponse
    {
        MarkLabel::dispatch($label, $parcel->id);

        return response()->json(['sent' => $label]);
    }

    public function late(Parcel $parcel, string $label): JsonResponse
    {
        MarkLate::dispatch($label, $parcel->id);

        return response()->json(['sent' => $label]);
    }
}
