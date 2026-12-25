<?php

namespace App\Jobs;

use App\Models\Mark;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use RuntimeException;
use Throwable;

/** Always fails, after a row: a worker tries it twice, the `sync` driver once. */
class RejectParcel implements ShouldQueue
{
    use Queueable;

    public int $tries = 2;

    public function __construct(public int $parcelId, public string $kind) {}

    public function handle(): void
    {
        Mark::create([
            'parcel_id' => $this->parcelId,
            'label' => $this->kind,
            'try_no' => $this->attempts(),
        ]);
        if ($this->kind === 'status') {
            abort(409, 'The parcel was returned.');
        }

        throw new RuntimeException("Parcel {$this->parcelId} was refused.");
    }

    public function failed(Throwable $e): void
    {
        Mark::create([
            'parcel_id' => $this->parcelId,
            'label' => 'failed',
            'note' => $e->getMessage(),
            'try_no' => 0,
        ]);
    }
}
