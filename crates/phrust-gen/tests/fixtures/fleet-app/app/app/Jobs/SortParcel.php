<?php

namespace App\Jobs;

use App\Models\Depot;
use App\Models\Parcel;
use App\Models\Routing;
use Illuminate\Bus\Queueable;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Bus\Dispatchable;
use Illuminate\Queue\InteractsWithQueue;
use Illuminate\Queue\SerializesModels;

/** Routes a sorted parcel through its depot, then asks the open depots to recount. */
class SortParcel implements ShouldQueue
{
    use Dispatchable;
    use InteractsWithQueue;
    use Queueable;
    use SerializesModels;

    public function __construct(public int $parcelId) {}

    public function handle(): void
    {
        $parcel = Parcel::query()->find($this->parcelId);
        if (! $parcel) {
            return;
        }

        $overweight = (int) ($parcel->meta['overweight_grams'] ?? 0);
        if ($parcel->depot_id !== null && $overweight > 0) {
            Routing::query()->create([
                'parcel_ref' => $parcel->id,
                'depot_ref' => $parcel->depot_id,
            ]);
        }

        $this->recount($parcel->fresh()->loadMissing('depot'));
    }

    private function recount(Parcel $parcel): void
    {
        Depot::query()->where('slots', '>', 0)->get()
            ->filter(fn (Depot $d): bool => $d->name !== $parcel->label)
            ->each(fn (Depot $d) => RecountDepot::dispatch($d->id));
    }
}
