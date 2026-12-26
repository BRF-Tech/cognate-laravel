<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

class Tag extends Model
{
    public $timestamps = false;

    public function lantern(): BelongsTo
    {
        return $this->belongsTo(Lantern::class);
    }

    public function keeper(): BelongsTo
    {
        return $this->belongsTo(Keeper::class);
    }

    public function crate(): BelongsTo
    {
        return $this->belongsTo(Crate::class);
    }

    public function match(): BelongsTo
    {
        return $this->belongsTo(Lantern::class, 'lantern_id');
    }

    public function parentID(): BelongsTo
    {
        return $this->belongsTo(Keeper::class, 'keeper_id');
    }

    public function holder(): BelongsTo
    {
        return $this->belongsTo(Crate::class, 'crate_id');
    }

    public function shelf(): BelongsTo
    {
        return $this->belongsTo(Shelf::class);
    }
}
