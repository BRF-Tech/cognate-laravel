<?php

namespace App\Jobs;

use App\Models\Mark;
use App\Models\Parcel;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use RuntimeException;

/** Each run leaves its sender's label; on a held parcel it fails for good. */
class MarkLabel implements ShouldQueue
{
    use Queueable;

    public int $tries = 1;

    public function __construct(public string $label, public int $parcelId) {}

    public function handle(): void
    {
        $parcel = Parcel::findOrFail($this->parcelId);
        if ($parcel->status === 'held') {
            throw new RuntimeException('The parcel is on hold.');
        }
        Mark::create(['parcel_id' => $parcel->id, 'seen' => $this->label]);
    }
}
