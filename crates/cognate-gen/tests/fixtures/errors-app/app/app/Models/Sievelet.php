<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;

/** A closure global scope added in `booted()`: only the rows whose `live` is 1. */
class Sievelet extends Model
{
    protected $guarded = [];

    protected static function booted(): void
    {
        static::addGlobalScope('live', function (Builder $query) {
            $query->where('live', 1);
        });
    }

    public static function codeRows()
    {
        return static::query()->where('code', 'a')->get();
    }
}
