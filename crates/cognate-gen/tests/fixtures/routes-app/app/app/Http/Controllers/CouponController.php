<?php

namespace App\Http\Controllers;

use App\Models\Coupon;
use App\Models\Fair;
use App\Models\Roll;
use App\Printing\CouponPrinter;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;

/** Prints a fair's coupons and punches them. */
class CouponController
{
    public function issue(Request $request): JsonResponse
    {
        $data = $request->validate([
            'fair_id' => 'required|integer',
            'count' => 'nullable|integer|min:1|max:20',
            'stem' => 'nullable|string|alpha_dash|max:8',
            'uses' => 'nullable|integer|min:1|max:9',
            'gift_id' => 'nullable|integer',
            'mode' => 'nullable|in:hand,post',
            'closes_at' => 'nullable|date',
        ]);

        $fair = Fair::findOrFail($data['fair_id']);

        if (! empty($data['gift_id'])) {
            $valid = $fair->pool
                && $fair->pool->gifts()->whereKey($data['gift_id'])->exists();
            if (! $valid) {
                return response()->json(['message' => 'No such gift.'], 422);
            }
        }

        $count = $data['count'] ?? 1;

        $roll = $fair->rolls()->create([
            'name' => 'Fair '.now()->format('Y-m-d H:i'),
            'quantity' => $count,
            'stem' => $data['stem'] ?? null,
            'max_uses' => $data['uses'] ?? 1,
            'mode' => $data['mode'] ?? 'hand',
            'gift_id' => $data['gift_id'] ?? null,
            'closes_at' => $data['closes_at'] ?? null,
        ]);

        app(CouponPrinter::class)->print($roll);

        return response()->json([
            'roll_id' => $roll->id,
            'count' => $count,
            'coupons' => $roll->coupons()->pluck('code')->all(),
        ], 201);
    }

    /** Counted codes, each coupon on its own: what is written stays when a later one fails. */
    public function number(Request $request): JsonResponse
    {
        $data = $request->validate([
            'count' => 'required|integer|min:0|max:9',
            'stem' => 'nullable|string|max:8',
            'closes_at' => 'nullable|date',
        ]);
        $fair = Fair::findOrFail(1);
        $roll = $fair->rolls()->create(['name' => 'counted', 'quantity' => $data['count'], 'stem' => $data['stem'] ?? null, 'max_uses' => 1, 'closes_at' => $data['closes_at'] ?? null]);
        $printed = app(CouponPrinter::class)->number($roll);

        return response()->json(['printed' => $printed, 'coupons' => $roll->coupons()->pluck('code')->all()], 201);
    }

    /** The same in a transaction: all of the roll, or nothing. */
    public function inside(Request $request): JsonResponse
    {
        $data = $request->validate(['count' => 'required|integer|min:0|max:9', 'stem' => 'required|string|max:8']);
        $printed = DB::transaction(function () use ($data): int {
            $fair = Fair::findOrFail(1);
            $roll = $fair->rolls()->create(['name' => 'counted', 'quantity' => $data['count'], 'stem' => $data['stem'], 'max_uses' => 1, 'closes_at' => null]);

            return app(CouponPrinter::class)->number($roll);
        });

        return response()->json(['printed' => $printed], 201);
    }

    /** Uses a coupon once: the row stays locked until the use is written. */
    public function punch(Request $request): JsonResponse
    {
        $data = $request->validate(['code' => 'required|string|max:40']);
        $left = DB::transaction(function () use ($data): int {
            $coupon = Coupon::query()->where('code', $data['code'])->lockForUpdate()->firstOrFail();
            if ($coupon->closes_at !== null && $coupon->closes_at->isPast()) {
                return -2;
            }
            if ($coupon->uses >= $coupon->max_uses) {
                return -1;
            }
            $coupon->increment('uses');

            return $coupon->max_uses - $coupon->uses;
        });
        if ($left < 0) {
            return response()->json(['message' => $left === -1 ? 'Used.' : 'Closed.'], 409);
        }

        return response()->json(['left' => $left]);
    }

    /** A roll's quantity and gift, changed only where the request gives another number. */
    public function resize(Request $request, int $id): JsonResponse
    {
        $data = $request->validate(['quantity' => 'required|integer|min:0|max:9', 'gift_id' => 'required|integer']);
        $roll = Roll::findOrFail($id);
        $roll->update(['quantity' => $data['quantity'], 'gift_id' => $data['gift_id']]);

        return response()->json(['quantity' => $roll->quantity]);
    }
}
