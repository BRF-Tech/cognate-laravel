<?php

declare(strict_types=1);

namespace App\Jobs;

use App\Models\Partner;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Illuminate\Support\Facades\Http;
use RuntimeException;

/**
 * Tells a billing partner that one of its invoices was paid. The partner checks an HMAC of the
 * JSON document; any answer outside 2xx is kept as a rejected notice and the job runs again.
 */
class NotifyPartnerOfPaidInvoice implements ShouldQueue
{
    use Queueable;

    public int $tries = 3;

    public function __construct(
        public int $partnerId,
        public string $invoiceNumber,
        public int $amountCents,
        public string $currency,
    ) {}

    /** Seconds before the second and the third try. */
    public function backoff(): array
    {
        return [45, 600];
    }

    public function handle(): void
    {
        $partner = Partner::find($this->partnerId);
        if ($partner === null || ! $partner->enabled) {
            return;
        }

        $document = json_encode([
            'invoice' => $this->invoiceNumber,
            'amount_cents' => $this->amountCents,
            'currency' => $this->currency,
            'state' => 'paid',
        ], JSON_THROW_ON_ERROR);
        $digest = hash_hmac('sha256', $document, $partner->shared_secret);

        $reply = Http::withHeaders(array_filter([
            'X-Partner-Key' => $partner->key_label,
            'X-Invoice-Digest' => 'hmac-sha256 '.$digest,
        ]))
            ->withBody($document, 'application/json')
            ->post($partner->callback_url);
        $accepted = $reply->successful();

        $partner->notices()->create([
            'invoice_number' => $this->invoiceNumber,
            'try_no' => $this->attempts(),
            'outcome' => $accepted ? 'acknowledged' : 'rejected',
            'http_code' => $reply->status(),
            'acknowledged_at' => $accepted ? now() : null,
            'retry_after' => $accepted ? null : now()->addSeconds($this->backoff()[$this->attempts() - 1] ?? 3600),
        ]);

        if (! $accepted) {
            throw new RuntimeException("Invoice {$this->invoiceNumber}: the partner answered HTTP {$reply->status()}");
        }
    }
}
