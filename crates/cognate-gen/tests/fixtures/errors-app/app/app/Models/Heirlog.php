<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A line of `HeirletObserver`'s log: what a write set or changed. */
class Heirlog extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return ['noted' => 'array'];
    }
}
