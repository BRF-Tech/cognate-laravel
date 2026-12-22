<?php

namespace App\Models;

use App\Models\Concerns\TouchesBook;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/** Touches its book, by a trait of the app's. */
class Sheet extends Model
{
    use TouchesBook;

    protected $guarded = [];

    public function book(): BelongsTo
    {
        return $this->belongsTo(Book::class);
    }
}
