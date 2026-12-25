<?php

namespace App\Jobs;

use App\Models\Mark;
use App\Models\Parcel;
use Illuminate\Contracts\Queue\ShouldQueueAfterCommit;
use Illuminate\Foundation\Queue\Queueable;

/** The same after the commit. A label `stop` makes it fail. */
class MarkLater implements ShouldQueueAfterCommit
{
    use Queueable;

    public function __construct(public int $parcelId, public string $label) {}

    public function handle(): void
    {
        $parcel = Parcel::findOrFail($this->parcelId);
        Mark::create([
            'parcel_id' => $parcel->id,
            'label' => $this->label,
            'seen' => $parcel->status,
            'try_no' => $this->attempts(),
        ]);
        if ($this->label === 'stop') {
            abort(409, 'The parcel is on hold.');
        }
    }
}
