<?php

namespace App\Services;

use App\Models\Order;

/** Reads orders with Eloquent: translated by the handler rules (`src/app_code.rs`). */
final class OrderStats
{
    public function countOpen(): int
    {
        return Order::query()->where('status', 'open')->count();
    }
}
