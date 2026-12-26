<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Keeper extends Model
{
    public $incrementing = false;

    protected $keyType = 'string';

    protected $fillable = ['id', 'name'];
}
