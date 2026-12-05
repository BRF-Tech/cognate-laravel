<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A room of a campus (in the campus's schema). */
class Room extends Model
{
    protected $fillable = ['code', 'seats'];
}
