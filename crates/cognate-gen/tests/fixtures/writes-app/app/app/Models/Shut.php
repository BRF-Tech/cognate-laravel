<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Says nothing of mass assignment: Eloquent guards every key. */
class Shut extends Model
{
    protected $table = 'shuts';
}
