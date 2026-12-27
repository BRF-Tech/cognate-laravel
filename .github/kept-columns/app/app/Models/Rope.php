<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

// No trigger and no foreign key's action writes for it.
class Rope extends Model
{
    public $timestamps = false;
}
