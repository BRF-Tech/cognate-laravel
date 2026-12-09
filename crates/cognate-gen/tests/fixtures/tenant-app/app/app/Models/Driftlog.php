<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Central: `sealed_at` (`timestamp(0) with time zone`) is hidden, and nothing makes it visible; `serial` is hidden too. */
class Driftlog extends Model
{
    protected $guarded = [];

    protected $hidden = ['sealed_at', 'serial'];
}
