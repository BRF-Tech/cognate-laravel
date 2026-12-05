<?php

namespace App\Jobs;

use App\Models\Invoice;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;

/** Issues the invoice of an order: the connection decides when (`after_commit`). */
class IssueInvoice implements ShouldQueue
{
    use Queueable;

    public function __construct(public int $orderId) {}

    public function handle(): void
    {
        $issued = Invoice::query()->where('order_id', $this->orderId)->count();
        if ($issued > 0) {
            return;
        }
    }
}
