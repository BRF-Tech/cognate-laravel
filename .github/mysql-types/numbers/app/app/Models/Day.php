<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Day extends Model
{
    public $timestamps = false;

    protected $table = 'days';

    protected $fillable = ['name', 'day'];
}
