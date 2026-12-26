<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Sounding extends Model
{
    public $timestamps = false;

    protected $table = 'soundings';

    protected $fillable = ['name', 'percent', 'plain', 'dbl', 'four', 'fourcast'];

    protected $casts = ['percent' => 'float', 'dbl' => 'float', 'fourcast' => 'float'];
}
