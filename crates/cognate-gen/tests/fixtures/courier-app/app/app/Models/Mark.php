<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** What a job leaves behind: which one ran, what it read, and on which attempt. */
class Mark extends Model
{
    public $timestamps = false;

    protected $guarded = [];
}
