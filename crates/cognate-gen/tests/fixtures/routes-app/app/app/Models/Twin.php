<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** The rows of buoys, without the observer. */
class Twin extends Model
{
    protected $table = 'buoys';

    protected $guarded = [];
}
