<?php

namespace App\Jobs;

use App\Models\Mark;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use RuntimeException;

/** Its first try fails, so that the job waits in the queue for a later time. */
class MarkLate implements ShouldQueue
{
    use Queueable;

    public int $tries = 2;

    public int $backoff = 2;

    public function __construct(public string $label, public int $parcelId) {}

    public function handle(): void
    {
        if ($this->attempts() < 2) {
            throw new RuntimeException('Not yet.');
        }
        Mark::create(['parcel_id' => $this->parcelId, 'seen' => $this->label]);
    }
}
