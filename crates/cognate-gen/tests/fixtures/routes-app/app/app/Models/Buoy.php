<?php

namespace App\Models;

use App\Observers\BuoyObserver;
use Illuminate\Database\Eloquent\Attributes\ObservedBy;
use Illuminate\Database\Eloquent\Model;

#[ObservedBy(BuoyObserver::class)]
class Buoy extends Model
{
    protected $guarded = [];

    protected $casts = ['lit' => 'boolean', 'marks' => 'array'];

    public function barge()
    {
        return $this->belongsTo(Barge::class);
    }
}
