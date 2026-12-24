<?php

namespace App\Models;

use App\Enums\Binding;
use App\Enums\Stock;
use App\Enums\Wear;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

class Book extends Model
{
    protected $guarded = [];

    protected $casts = ['stock' => Stock::class, 'binding' => Binding::class, 'wear' => Wear::class];

    public function shelf(): BelongsTo
    {
        return $this->belongsTo(Shelf::class);
    }
}
