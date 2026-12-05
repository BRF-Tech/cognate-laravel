<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** A shelf of the reading room. */
class Shelf extends Model
{
    protected $fillable = ['name', 'open'];

    public function volumes(): HasMany
    {
        return $this->hasMany(Volume::class);
    }

    protected function casts(): array
    {
        return ['open' => 'boolean'];
    }
}
