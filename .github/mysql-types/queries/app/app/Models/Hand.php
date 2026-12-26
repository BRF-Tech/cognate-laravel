<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

class Hand extends Model
{
    public $timestamps = false;

    protected $fillable = ['boat_id', 'name', 'grade'];

    public function boat(): BelongsTo
    {
        return $this->belongsTo(Boat::class);
    }
}
