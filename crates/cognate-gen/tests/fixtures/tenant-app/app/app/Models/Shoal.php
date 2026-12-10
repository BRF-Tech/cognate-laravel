<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Central: time columns without a date cast, `spotted_at` (`timestamp(0) without time zone`) and `fine_at` (`timestamp(6) without time zone`, a type the time table doesn't cover). */
class Shoal extends Model
{
    protected $guarded = [];
}
