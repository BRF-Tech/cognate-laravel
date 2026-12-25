<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Logline extends Model
{
    protected $guarded = [];

    protected $casts = ['changes' => 'array'];

    public $timestamps = false;
}
