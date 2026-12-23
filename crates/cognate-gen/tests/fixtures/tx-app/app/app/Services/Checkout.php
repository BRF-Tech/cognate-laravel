<?php

namespace App\Services;

use App\Jobs\IssueInvoice;
use App\Jobs\NotifyWarehouse;
use App\Models\Order;
use Illuminate\Support\Facades\DB;

/** Places an order: the order, its jobs and the checks run in one transaction. */
final class Checkout
{
    public function place(string $number, int $total): Order
    {
        return DB::transaction(function () use ($number, $total): Order {
            $order = Order::create(['number' => $number, 'total' => $total, 'status' => 'placed', 'revision' => 1]);

            IssueInvoice::dispatch($order->id);
            NotifyWarehouse::dispatch($order->id);

            if ($total > 1000) {
                abort(422, 'The order total is over the limit.');
            }

            return $order;
        });
    }

    /** The order with this number, opened again: a new one, or the old one one revision on. */
    public function reopen(string $number): Order
    {
        $order = Order::firstOrCreate(['number' => $number], ['total' => 0, 'status' => 'open', 'revision' => 0]);
        if (! $order->wasRecentlyCreated) {
            $this->bump($order);
        }

        return $order;
    }

    private function bump(Order $order): void
    {
        $order->revision += 1;
        $order->save();
    }
}
