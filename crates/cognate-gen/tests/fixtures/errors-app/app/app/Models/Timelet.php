<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * Time columns without a date cast: `ustamp` (a SQLite `datetime`), `rstamp` (a `timestamp`, a
 * type the time table doesn't cover) and `mstamp` (set through a mutator). PHP keeps a value
 * given to them as it is: the attribute is the text, which the model's JSON shows as stored.
 */
class Timelet extends Model
{
    protected $guarded = [];

    public function setMstampAttribute($value): void
    {
        $this->attributes['mstamp'] = $value;
    }
}
