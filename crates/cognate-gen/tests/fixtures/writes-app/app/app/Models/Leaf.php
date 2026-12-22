<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/** Touches nothing, and fills its label only. */
class Leaf extends Model
{
    protected $touches = [];

    protected $fillable = ['label'];

    public function book(): BelongsTo
    {
        return $this->belongsTo(Book::class);
    }
}
