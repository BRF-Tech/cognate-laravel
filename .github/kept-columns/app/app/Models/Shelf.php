<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;

class Shelf extends Model
{
    public $timestamps = false;

    protected static function booted(): void
    {
        static::addGlobalScope('open', fn (Builder $query) => $query->where('open', true));
    }
}
