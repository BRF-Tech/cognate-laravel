<?php

declare(strict_types=1);

namespace App\Jobs;

use App\Models\Mark;
use App\Models\Partner;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Illuminate\Support\Facades\Http;
use RuntimeException;

/** Tells a partner about a parcel, signed with the partner's secret. */
class NotifyPartner implements ShouldQueue
{
    use Queueable;

    public int $tries = 3;

    public function __construct(public int $partnerId, public int $parcelId, public string $state) {}

    /** Seconds before the second and the third try. */
    public function backoff(): array
    {
        return [30, 300];
    }

    public function handle(): void
    {
        $partner = Partner::find($this->partnerId);
        if ($partner === null) {
            return;
        }
        $document = json_encode(['parcel' => $this->parcelId, 'state' => $this->state], JSON_THROW_ON_ERROR);
        $digest = hash_hmac('sha256', $document, $partner->secret);

        $reply = Http::withHeaders(array_filter([
            'X-Partner-Key' => $partner->label,
            'X-Digest' => 'sha256='.$digest,
        ]))
            ->withBody($document, 'application/json')
            ->post($partner->url);

        Mark::create([
            'parcel_id' => $this->parcelId,
            'label' => $reply->successful() ? 'told' : 'untold',
            'seen' => (string) $reply->status(),
            'note' => $reply->body(),
            'try_no' => $this->attempts(),
        ]);
        if (! $reply->successful()) {
            throw new RuntimeException("The partner answered {$reply->status()}.");
        }
    }
}
