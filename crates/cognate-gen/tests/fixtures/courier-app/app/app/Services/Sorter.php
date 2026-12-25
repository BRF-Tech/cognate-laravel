<?php

namespace App\Services;

use App\Jobs\MarkParcel;
use App\Models\Parcel;
use Illuminate\Support\Facades\DB;

final class Sorter
{
    /** Sends its job from inside the transaction it opens. */
    public function sort(Parcel $parcel): Parcel
    {
        return DB::transaction(function () use ($parcel): Parcel {
            $parcel->update(['status' => 'sorted']);
            MarkParcel::dispatch($parcel->id, 'sorter');
            $parcel->update(['status' => 'shelved']);

            return $parcel;
        });
    }
}
