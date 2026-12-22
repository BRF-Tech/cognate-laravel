<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Fills every column of its table but `rank`. */
class Fenced extends Model
{
    protected $guarded = ['rank'];
}
