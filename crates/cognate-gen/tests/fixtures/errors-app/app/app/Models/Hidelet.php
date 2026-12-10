<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * A time column without a date cast that the model's JSON hides (`$hidden`), and nothing makes
 * visible: the JSON is PHP's without it.
 */
class Hidelet extends Model
{
    protected $guarded = [];

    protected $hidden = ['hstamp'];
}
