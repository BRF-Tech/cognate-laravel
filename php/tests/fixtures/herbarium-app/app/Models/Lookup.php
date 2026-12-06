<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A page someone looked at, in the herbarium's schema only: the central schema has no such table. */
class Lookup extends Model
{
    protected $fillable = ['page'];
}
