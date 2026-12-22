<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** The parent of `Child`: no timestamps, nothing guarded. */
abstract class Record extends Model
{
    public $timestamps = false;

    protected $guarded = [];
}
