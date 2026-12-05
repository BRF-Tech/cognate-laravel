<?php

namespace App\Observers;

use App\Models\Invoice;
use App\Models\Order;

/** Counts an order's revisions as its invoices are issued. */
class InvoiceObserver
{
    public function created(Invoice $invoice): void
    {
        $order = Order::find($invoice->order_id);
        if ($order === null) {
            return;
        }
        $order->increment('revision');
    }

    public function deleted(Invoice $invoice): void
    {
        $order = Order::find($invoice->order_id);
    }
}
