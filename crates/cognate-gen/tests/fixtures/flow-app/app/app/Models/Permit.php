<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Permit extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return ['uses' => 'integer', 'max_uses' => 'integer', 'held_at' => 'datetime', 'expires_at' => 'datetime'];
    }

    public function holder(): BelongsTo
    {
        return $this->belongsTo(Holder::class);
    }

    public function visits(): HasMany
    {
        return $this->hasMany(Visit::class);
    }
}
