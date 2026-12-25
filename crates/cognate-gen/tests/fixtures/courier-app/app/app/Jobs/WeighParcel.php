<?php

namespace App\Jobs;

use App\Models\Mark;
use App\Models\Parcel;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Throwable;

/** Carries a model: PHP stores its key and reads the row again when the job runs. */
class WeighParcel implements ShouldQueue
{
    use Queueable;

    public function __construct(public Parcel $parcel, public int $grams) {}

    public function handle(): void
    {
        Mark::create([
            'parcel_id' => $this->parcel->id,
            'label' => 'weighed',
            'seen' => $this->parcel->status,
            'try_no' => $this->attempts(),
        ]);
        $parcel = $this->parcel;
        if ($parcel->grams !== null && $parcel->grams > 0) {
            Mark::create(['parcel_id' => $parcel->id, 'label' => 'was', 'try_no' => $parcel->grams]);
        }
        $parcel->update(['grams' => $this->grams]);
        if ($this->grams > 1000) {
            abort(422, 'Too heavy.');
        }
    }

    public function failed(Throwable $e): void
    {
        Mark::create([
            'parcel_id' => $this->parcel->id,
            'label' => 'not weighed',
            'seen' => $this->parcel->status,
            'note' => $e->getMessage(),
            'try_no' => 0,
        ]);
    }
}
