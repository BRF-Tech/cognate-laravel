<?php

namespace App\Http\Controllers;

use App\Enums\ParcelState;
use App\Http\Requests\ParcelChangeRequest;
use App\Http\Requests\ParcelStoreRequest;
use App\Models\Parcel;

/** A form's text written to an integer column and to a column with an enum cast. */
class ParcelFormController
{
    public function store(ParcelStoreRequest $request)
    {
        $data = $request->safe()->except(['note']);
        Parcel::create($data);

        return response()->json(['ok' => true]);
    }

    public function change(ParcelChangeRequest $request, Parcel $parcel)
    {
        $parcel->update($request->safe()->except('note'));

        return response()->json(['ok' => true]);
    }

    public function open()
    {
        Parcel::create(['grams' => 1, 'state' => ParcelState::OnTheWay]);

        return response()->json(['ok' => true]);
    }

    public function show(Parcel $parcel)
    {
        return response()->json([
            'depot' => $parcel->depot_id,
            'state' => $parcel->state->value,
            'grams' => $parcel->grams,
            'updated_at' => $parcel->updated_at,
        ]);
    }
}
