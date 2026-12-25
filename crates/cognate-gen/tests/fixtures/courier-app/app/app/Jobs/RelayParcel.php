<?php

namespace App\Jobs;

use App\Models\Mark;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;

/** A job that sends another one. */
class RelayParcel implements ShouldQueue
{
    use Queueable;

    public function __construct(public int $parcelId) {}

    public function handle(): void
    {
        Mark::create(['parcel_id' => $this->parcelId, 'label' => 'relay', 'try_no' => $this->attempts()]);
        MarkParcel::dispatch($this->parcelId, 'relayed');
    }
}
