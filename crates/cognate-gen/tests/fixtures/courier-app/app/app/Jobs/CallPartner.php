<?php

declare(strict_types=1);

namespace App\Jobs;

use App\Models\Mark;
use App\Models\Partner;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Illuminate\Support\Facades\Http;
use Throwable;

/** Reads a partner's page: a URL the client refuses is the job's failure, with the client's words. */
class CallPartner implements ShouldQueue
{
    use Queueable;

    public int $tries = 2;

    public function __construct(public int $partnerId, public int $parcelId) {}

    public function handle(): void
    {
        $partner = Partner::findOrFail($this->partnerId);
        Mark::create(['parcel_id' => $this->parcelId, 'label' => 'calling', 'try_no' => $this->attempts()]);
        $page = Http::get($partner->url);
        Mark::create([
            'parcel_id' => $this->parcelId,
            'label' => 'called',
            'seen' => (string) $page->status(),
            'note' => $page->body(),
            'try_no' => $this->attempts(),
        ]);
    }

    public function failed(Throwable $e): void
    {
        Mark::create(['parcel_id' => $this->parcelId, 'label' => 'refused', 'note' => $e->getMessage(), 'try_no' => 0]);
    }
}
