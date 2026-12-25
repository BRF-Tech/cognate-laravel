<?php

namespace App\Models;

use App\Observers\RollObserver;
use Illuminate\Database\Eloquent\Attributes\ObservedBy;
use Illuminate\Database\Eloquent\Model;

/** The coupons one request prints. */
#[ObservedBy(RollObserver::class)]
class Roll extends Model
{
    protected $guarded = [];

    protected $casts = ['quantity' => 'integer', 'max_uses' => 'integer', 'closes_at' => 'datetime'];

    public function coupons()
    {
        return $this->hasMany(Coupon::class);
    }
}
