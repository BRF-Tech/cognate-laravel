<?php

namespace App\Jobs;

use App\Models\Order;
use Illuminate\Contracts\Queue\ShouldQueueAfterCommit;
use Illuminate\Foundation\Queue\Queueable;

/** Tells the warehouse about an order once the order is committed. */
class NotifyWarehouse implements ShouldQueueAfterCommit
{
    use Queueable;

    public function __construct(public int $orderId, public string $note = 'new') {}

    public function handle(): void
    {
        $order = Order::find($this->orderId);
    }
}
