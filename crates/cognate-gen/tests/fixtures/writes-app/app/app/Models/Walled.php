<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Guarded;
use Illuminate\Database\Eloquent\Model;

/** Fills every column of its table but `rank`, by its attribute. */
#[Guarded(['rank'])]
class Walled extends Model
{
    protected $table = 'walleds';
}
