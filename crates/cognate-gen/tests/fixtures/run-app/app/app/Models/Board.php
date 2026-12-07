<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema. */
class Board extends Model
{
    protected $fillable = ['title'];
}
