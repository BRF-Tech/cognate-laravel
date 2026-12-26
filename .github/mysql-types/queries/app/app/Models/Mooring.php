<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Mooring extends Model
{
    public $timestamps = false;

    public $incrementing = false;

    protected $keyType = 'string';

    protected $fillable = ['id', 'name'];
}
