<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A virtual attribute (`shimmer`) PHP's JSON shows only once something appends it. */
class Plinth extends Model
{
    protected $guarded = [];

    public $timestamps = false;

    public function getShimmerAttribute(): string
    {
        return $this->gloss.'~';
    }
}
