<?php

namespace App\Events;

use Illuminate\Foundation\Events\Dispatchable;

final class PaymentSettled
{
    use Dispatchable;

    public function __construct(
        public readonly int $paymentId,
        public readonly string $channel,
    ) {}
}
