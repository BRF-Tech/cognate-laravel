<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Fare extends Model
{
    public $timestamps = false;

    protected $casts = ['day' => 'date'];
}
