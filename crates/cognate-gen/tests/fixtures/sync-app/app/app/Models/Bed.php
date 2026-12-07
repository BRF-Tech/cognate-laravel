<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** A raised bed in the greenhouse, with the seedlings planted in it. */
class Bed extends Model
{
    protected $fillable = ['code', 'zone', 'capacity', 'heated'];

    public function seedlings(): HasMany
    {
        return $this->hasMany(Seedling::class);
    }

    /** The bed's tallest seedling, or null when nothing grows in it yet. */
    public function tallestSeedling(): ?Seedling
    {
        return $this->seedlings()->orderByDesc('height_mm')->first();
    }

    protected function casts(): array
    {
        return [
            'heated' => 'boolean',
        ];
    }
}
