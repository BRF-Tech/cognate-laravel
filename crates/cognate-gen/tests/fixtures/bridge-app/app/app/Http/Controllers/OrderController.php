<?php

namespace App\Http\Controllers;

use App\Models\Order;
use Illuminate\Support\Facades\Auth;

class OrderController extends Controller
{
    public function show(Order $order)
    {
        return response()->json(['reference' => $order->reference]);
    }

    public function label(Order $order)
    {
        $order->attachLabel('urgent', 3);

        return response()->json(['labelled' => $order->reference]);
    }

    public function staff()
    {
        if (! Auth::guard('staff')->check()) {
            abort(403);
        }

        return ['staff' => Auth::guard('staff')->id()];
    }

    public function leave()
    {
        abort_unless(Auth::guard('staff')->check(), 403);
        session()->forget('acting_for');

        return redirect('/staff');
    }

    /** Eloquent's own `makeHiddenIf()`, not the package trait's: PHP's JSON leaves `reference` out. */
    public function conceal(Order $order)
    {
        $order->makeHiddenIf(true, 'reference');

        return $order;
    }
}
