<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A model whose table the database schema that was read doesn't have, with casts of its own. */
class Cairn extends Model
{
    protected $guarded = [];

    protected $casts = [
        'depth' => 'float',
        'built_at' => 'datetime',
        'open' => 'boolean',
    ];
}
