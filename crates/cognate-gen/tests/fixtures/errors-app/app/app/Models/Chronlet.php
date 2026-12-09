<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * Date columns for the change check of `update()`, `save()` and `updateOrCreate()`: `datetime`
 * and `immutable_datetime` casts, a `datetime` cast model:show doesn't report (`wstamp`), a
 * timestamp column without a cast, a custom-format `datetime` cast, a `timestamp` cast, a
 * cast the source declares otherwise than model:show reported it (`vstamp`, a stale fact), a
 * `date` cast, and a `float` one beside them.
 */
class Chronlet extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'jstamp' => 'datetime',
            'kstamp' => 'immutable_datetime',
            'wstamp' => 'datetime',
            'fstamp' => 'datetime:Y-m-d H:i',
            'tstamp' => 'timestamp',
            'vstamp' => 'datetime:Y-m-d',
            'qday' => 'date',
            'qrate' => 'float',
        ];
    }
}
