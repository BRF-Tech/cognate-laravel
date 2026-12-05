<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A seed tray that one gardener claims at a time. */
class Tray extends Model
{
    protected $fillable = ['label', 'state', 'holder'];
}
