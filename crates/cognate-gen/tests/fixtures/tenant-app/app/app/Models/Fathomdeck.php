<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * Central, and a model model:show reported no attributes for: `ddouble` (`double precision`) has no
 * cast in its source either, `dcast` (`double precision`) has its own literal `float` cast.
 */
class Fathomdeck extends Model
{
    protected $guarded = [];

    protected $casts = ['dcast' => 'float'];
}
