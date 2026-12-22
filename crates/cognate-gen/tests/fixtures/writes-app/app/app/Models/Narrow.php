<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Fills `label` and `note`. */
class Narrow extends Model
{
    protected $fillable = ['label', 'note'];
}
