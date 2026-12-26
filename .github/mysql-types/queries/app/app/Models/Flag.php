<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Flag extends Model
{
    public $timestamps = false;

    protected $fillable = ['tag', 'note'];
}
