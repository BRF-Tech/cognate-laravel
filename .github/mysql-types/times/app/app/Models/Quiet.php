<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Quiet extends Model
{
    public $timestamps = false;

    protected $table = 'raws';

    protected $fillable = ['name'];

    protected $hidden = ['seen_at'];
}
