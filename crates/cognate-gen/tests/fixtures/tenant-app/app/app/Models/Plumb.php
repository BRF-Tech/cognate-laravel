<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A `float` cast model:show confirmed on a `numeric(8,2)` column. */
class Plumb extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected $casts = [
        'depth' => 'float',
    ];
}
