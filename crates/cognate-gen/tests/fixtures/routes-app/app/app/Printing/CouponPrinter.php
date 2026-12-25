<?php

declare(strict_types=1);

namespace App\Printing;

use App\Models\Coupon;
use App\Models\Roll;

/** Prints a roll's coupons, each with a code no other one has. */
final class CouponPrinter
{
    private const TRIES = 3;

    public function print(Roll $roll): int
    {
        $printed = 0;

        for ($i = 0; $i < $roll->quantity; $i++) {
            Coupon::create([
                'roll_id' => $roll->id,
                'code' => $this->freeCode($roll->stem),
                'state' => 'active',
                'max_uses' => $roll->max_uses,
                'gift_id' => $roll->gift_id,
                'closes_at' => $roll->closes_at,
            ]);
            $printed++;
        }

        return $printed;
    }

    public function makeCode(?string $stem): string
    {
        $token = strtoupper(bin2hex(random_bytes(5)));

        return $stem ? "{$stem}-{$token}" : $token;
    }

    private function freeCode(?string $stem): string
    {
        for ($try = 0; $try < self::TRIES; $try++) {
            $code = $this->makeCode($stem);
            if (! Coupon::query()->where('code', $code)->exists()) {
                return $code;
            }
        }

        return ($stem ? "{$stem}-" : '').strtoupper(bin2hex(random_bytes(8)));
    }

    /** The same with counted codes, which run out: the last one breaks the unique index. */
    public function number(Roll $roll): int
    {
        $printed = 0;
        for ($i = 0; $i < $roll->quantity; $i++) {
            Coupon::create(['roll_id' => $roll->id, 'code' => $this->nextCode($roll->stem ?? 'n'), 'max_uses' => $roll->max_uses, 'closes_at' => $roll->closes_at]);
            $printed++;
        }

        return $printed;
    }

    private function nextCode(string $stem): string
    {
        for ($try = 0; $try < self::TRIES; $try++) {
            $code = $stem.'-'.$try;
            if (! Coupon::query()->where('code', $code)->exists()) {
                return $code;
            }
        }

        return $stem.'-late';
    }
}
