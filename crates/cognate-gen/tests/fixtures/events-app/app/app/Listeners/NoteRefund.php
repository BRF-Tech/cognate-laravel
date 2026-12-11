<?php

namespace App\Listeners;

use App\Events\RefundNoted;
use App\Models\LedgerNote;
use Illuminate\Container\Attributes\Singleton;

/** A listener the container keeps one instance of (`#[Singleton]`). */
#[Singleton]
class NoteRefund
{
    public function handle(RefundNoted $event): void
    {
        LedgerNote::create([
            'payment_id' => $event->paymentId,
            'text' => 'refund noted',
        ]);
    }
}
