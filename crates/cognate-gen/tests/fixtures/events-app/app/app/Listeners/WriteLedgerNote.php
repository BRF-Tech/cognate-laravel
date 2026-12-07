<?php

namespace App\Listeners;

use App\Events\PaymentSettled;
use App\Models\LedgerNote;
use App\Models\Payment;

class WriteLedgerNote
{
    public function handle(PaymentSettled $event): void
    {
        $payment = Payment::find($event->paymentId);
        if ($payment === null) {
            return;
        }

        LedgerNote::create([
            'payment_id' => $payment->id,
            'text' => 'settled via '.$event->channel,
        ]);
    }
}
