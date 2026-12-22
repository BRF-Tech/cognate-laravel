<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Unguarded;
use Illuminate\Database\Eloquent\Model;

/** Guards nothing, by its attribute. */
#[Unguarded]
class Opened extends Model
{
    protected $table = 'openeds';
}
