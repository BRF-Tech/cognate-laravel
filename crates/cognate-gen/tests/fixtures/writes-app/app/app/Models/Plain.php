<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** No timestamps, on a table that has the columns. */
class Plain extends Model
{
    public $timestamps = false;

    protected $guarded = [];
}
