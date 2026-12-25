<?php

namespace App\Jobs;

use App\Models\Mark;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;

/** An option the generator doesn't translate: what sends this job answers 501 before it writes. */
class SealParcel implements ShouldQueue
{
    use Queueable;

    public bool $failOnTimeout = true;

    public function __construct(public int $parcelId) {}

    public function handle(): void
    {
        Mark::create(['parcel_id' => $this->parcelId, 'label' => 'sealed', 'try_no' => 1]);
    }
}
