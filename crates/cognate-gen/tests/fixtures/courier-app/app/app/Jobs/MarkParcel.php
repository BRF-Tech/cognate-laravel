<?php

namespace App\Jobs;

use App\Models\Mark;
use App\Models\Parcel;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;

/** Writes the status it reads: when it ran shows in the row. */
class MarkParcel implements ShouldQueue
{
    use Queueable;

    public function __construct(public int $parcelId, public string $label = 'mark', public ?string $note = null) {}

    public function handle(): void
    {
        $parcel = Parcel::findOrFail($this->parcelId);
        Mark::create([
            'parcel_id' => $parcel->id,
            'label' => $this->label,
            'seen' => $parcel->status,
            'note' => $this->note,
            'try_no' => $this->attempts(),
        ]);
    }
}
