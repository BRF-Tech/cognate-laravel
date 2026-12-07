<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/** A plant growing in a bed; its observers keep the greenhouse journal. */
class Seedling extends Model
{
    protected $fillable = ['bed_id', 'tag', 'species', 'height_mm', 'traits'];

    public function bed(): BelongsTo
    {
        return $this->belongsTo(Bed::class);
    }

    protected function casts(): array
    {
        return [
            'traits' => 'array',
        ];
    }
}
