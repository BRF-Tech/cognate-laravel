<?php

namespace App\Models;

use App\Enums\Stock;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

class Book extends Model
{
    protected $guarded = [];

    protected $casts = ['stock' => Stock::class];

    public function shelf(): BelongsTo
    {
        return $this->belongsTo(Shelf::class);
    }
}
