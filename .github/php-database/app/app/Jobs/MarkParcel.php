<?php

namespace App\Jobs;

use App\Models\Mark;
use App\Models\Parcel;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;

/** Each run leaves a row. */
class MarkParcel implements ShouldQueue
{
    use Queueable;

    public function __construct(public int $parcelId) {}

    public function handle(): void
    {
        $parcel = Parcel::findOrFail($this->parcelId);
        Mark::create(['parcel_id' => $parcel->id, 'seen' => $parcel->status]);
    }
}
