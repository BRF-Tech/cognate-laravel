<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Coupon extends Model
{
    protected $guarded = [];

    protected $casts = ['max_uses' => 'integer', 'uses' => 'integer', 'closes_at' => 'datetime'];
}
