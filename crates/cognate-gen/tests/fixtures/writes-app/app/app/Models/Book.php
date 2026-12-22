<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** The parent `Page` and `Leaf` touch. */
class Book extends Model
{
    protected $guarded = [];

    public function leaves(): HasMany
    {
        return $this->hasMany(Leaf::class);
    }
}
