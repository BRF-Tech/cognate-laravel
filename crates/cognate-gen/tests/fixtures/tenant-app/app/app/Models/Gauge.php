<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * In the tenant's schema (model:show reported no attributes): each cast its own `casts()`
 * declares is one the generator models exactly on its column's type (`float` on `double
 * precision`, `integer`, `string` on text, `boolean`, `datetime` on a timestamp, `date`,
 * `decimal:2` on `numeric(8,2)`), so the model is generated as if model:show had confirmed them.
 */
class Gauge extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'pitch' => 'float',
            'tally' => 'integer',
            'caption' => 'string',
            'armed' => 'boolean',
            'logged_at' => 'datetime',
            'logged_on' => 'date',
            'ballast' => 'decimal:2',
        ];
    }
}
