<?php

namespace App\Events;

use Illuminate\Foundation\Events\Dispatchable;

final class OrderShipped
{
    use Dispatchable;

    public function __construct(public readonly int $orderId) {}
}
