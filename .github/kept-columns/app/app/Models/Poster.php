<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;

class Poster extends Model
{
    public $timestamps = false;

    public function scopeActive(Builder $query): Builder
    {
        return $query->where('code', 'A7');
    }

    public function scopeCoded(Builder $query): Builder
    {
        return $query->where('code', 'A7');
    }
}
