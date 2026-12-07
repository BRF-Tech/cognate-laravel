<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/** A parcel; `depot_id` is null until it is sorted, `meta` holds the sorter's notes. */
class Parcel extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'grams' => 'integer',
            'depot_id' => 'integer',
            'meta' => 'array',
        ];
    }

    public function depot(): BelongsTo
    {
        return $this->belongsTo(Depot::class);
    }
}
