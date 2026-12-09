<?php

namespace App\Http\Controllers;

use App\Events\OrderShipped;
use App\Jobs\IssueInvoice;
use App\Models\Invoice;
use App\Models\Order;
use App\Services\Checkout;
use Illuminate\Http\JsonResponse;
use Illuminate\Support\Facades\DB;

class OrderController
{
    public function __construct(private readonly Checkout $checkout) {}

    public function store(string $number, int $total): JsonResponse
    {
        $order = $this->checkout->place($number, $total);

        return response()->json(['id' => $order->id, 'status' => $order->status], 201);
    }

    public function confirm(Order $order): JsonResponse
    {
        DB::transaction(function () use ($order) {
            $order->update(['status' => 'confirmed']);
            dispatch(new IssueInvoice($order->id))->afterCommit();
        });

        return response()->json(['status' => $order->status]);
    }

    public function bill(Order $order): JsonResponse
    {
        $invoice = DB::transaction(function () use ($order) {
            $invoice = $order->invoices()->create(['amount' => $order->total]);

            return $invoice;
        });
        $issued = DB::transaction(fn () => Invoice::query()->where('order_id', $order->id)->count());

        IssueInvoice::dispatch($order->id)->onQueue('billing');

        return response()->json(['invoice' => $invoice->id, 'issued' => $issued], 201);
    }

    public function revise(Order $order): JsonResponse
    {
        $order->status = 'revised';
        $order->revision += 1;
        $order->save();
        $order->refresh();

        return response()->json(['status' => $order->status, 'revision' => $order->revision]);
    }

    public function reopen(string $number): JsonResponse
    {
        $order = $this->checkout->reopen($number);

        return response()->json(['id' => $order->id, 'revision' => $order->revision]);
    }

    public function ship(Order $order)
    {
        OrderShipped::dispatch($order->id);

        return response()->noContent();
    }

    public function queue(): JsonResponse
    {
        return response()->json(['connection' => config('queue.default')]);
    }

    /** The orders an `X-Order-Number` header names: how many, their numbers, and the first one's total. */
    public function lookup(\Illuminate\Http\Request $request): JsonResponse
    {
        $number = $request->header('X-Order-Number');
        $count = Order::where('number', $number)->count();
        $numbers = Order::where('number', $number)->pluck('number')->all();
        $order = Order::where('number', $number)->firstOrFail();

        return response()->json(['count' => $count, 'numbers' => $numbers, 'total' => $order->total]);
    }

    /** Whether the request carries a bearer token. */
    public function token(\Illuminate\Http\Request $request): JsonResponse
    {
        return response()->json(['token' => $request->bearerToken() !== null]);
    }

    /**
     * The order's parent. Without one, parent_id is null, and where() with null matches no row of
     * a NOT NULL column: none exists, no totals, and a 404 from firstOrFail() and findOrFail(null)
     * (ModelNotFoundException without a key), or from findOrFail($order->id) (with that key).
     */
    public function parent(Order $order): JsonResponse
    {
        $exists = Order::query()->where('id', $order->parent_id)->exists();
        $totals = Order::query()->where('id', $order->parent_id)->pluck('total')->all();
        $first = Order::query()->where('id', $order->parent_id)->firstOrFail();
        $parent = Order::query()->findOrFail($order->parent_id);
        $again = Order::query()->where('id', $order->parent_id)->findOrFail($order->id);

        return response()->json(['exists' => $exists, 'totals' => $totals, 'first' => $first->total, 'parent' => $parent->number, 'again' => $again->number]);
    }

    /** The order read again: fresh() as a copy (null once its row is gone), refresh() in place. */
    public function reload(Order $order): JsonResponse
    {
        $copy = $order->fresh();
        $order->refresh();

        return response()->json(['status' => $order->status, 'copy' => $copy]);
    }
}
