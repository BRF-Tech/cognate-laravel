<?php

declare(strict_types=1);

namespace App\Jobs;

use App\Models\Mark;
use App\Models\Partner;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Illuminate\Http\Client\ConnectionException;
use Illuminate\Support\Facades\Http;

/** The same, taking a failed connection for an answer; any other failure is the job's. */
class PollPartner implements ShouldQueue
{
    use Queueable;

    public function __construct(public int $partnerId, public ?int $parcelId = null) {}

    public function handle(): void
    {
        $partner = Partner::findOrFail($this->partnerId);
        Mark::create(['parcel_id' => $this->parcelId ?? 0, 'label' => 'polling', 'try_no' => $this->attempts()]);
        try {
            $page = Http::get($partner->url);
        } catch (ConnectionException $e) {
            Mark::create(['parcel_id' => $this->parcelId ?? 0, 'label' => 'unreached', 'try_no' => $this->attempts()]);

            return;
        }
        Mark::create([
            'parcel_id' => $this->parcelId ?? 0,
            'label' => $page->header('Content-Encoding') === '' ? 'plain' : 'encoded',
            'seen' => $page->header('Content-Length'),
            'note' => $page->body(),
            'try_no' => $this->attempts(),
        ]);
    }
}
