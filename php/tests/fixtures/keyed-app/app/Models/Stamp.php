<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Bound through Route::model(). */
class Stamp extends Model
{
    protected $fillable = ['label'];
}
