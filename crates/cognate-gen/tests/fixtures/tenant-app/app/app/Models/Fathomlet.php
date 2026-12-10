<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * Central, PostgreSQL float columns: `fdouble` (`double precision`) and `freal` (`real`) without a
 * cast, which PHP's PDO fetches as text before PHP 8.4 and as a float from 8.4; `fcast` (`double
 * precision`) cast to `float`, a float on every version; `fhide`, a `$hidden` `double precision`
 * column without a cast.
 */
class Fathomlet extends Model
{
    protected $guarded = [];

    protected $hidden = ['fhide'];

    protected $casts = ['fcast' => 'float'];
}
