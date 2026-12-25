<?php

declare(strict_types=1);

namespace App\Jobs;

use App\Models\Mark;
use App\Models\Partner;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Illuminate\Support\Facades\Http;

/** A question as JSON, then the page itself: what the client sends without a body of the app's own. */
class AskPartner implements ShouldQueue
{
    use Queueable;

    public function __construct(public int $partnerId, public int $parcelId) {}

    public function handle(): void
    {
        $partner = Partner::findOrFail($this->partnerId);
        $reply = Http::withToken($partner->secret)
            ->acceptJson()
            ->timeout(5)
            ->post($partner->url, ['parcel' => $this->parcelId, 'share' => 1.5, 'path' => 'a/ü', 'list' => []]);
        Mark::create(['parcel_id' => $this->parcelId, 'label' => 'asked', 'note' => $reply->body(), 'try_no' => $this->attempts()]);

        $page = Http::get($partner->url);
        Mark::create([
            'parcel_id' => $this->parcelId,
            'label' => $page->serverError() ? 'broken' : 'read',
            'seen' => $page->header('Content-Type'),
            'note' => $page->body(),
            'try_no' => $this->attempts(),
        ]);
    }
}
