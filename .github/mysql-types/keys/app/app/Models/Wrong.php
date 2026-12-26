<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Wrong extends Model
{
    public $timestamps = false;

    protected $table = 'shops';

    protected $fillable = ['name'];
}
