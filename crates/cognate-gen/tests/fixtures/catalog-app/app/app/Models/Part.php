<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A part of an edition. */
class Part extends Model
{
    protected $fillable = ['edition_id', 'code', 'title', 'position'];
}
