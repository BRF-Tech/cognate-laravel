<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Stamp extends Model
{
    public $timestamps = false;

    protected $fillable = ['name', 'expires_at', 'needed_at', 'starts_on', 'exact_at', 'exact_on', 'body', 'small', 'big'];

    protected $casts = ['expires_at' => 'datetime', 'needed_at' => 'datetime', 'starts_on' => 'datetime', 'exact_at' => 'datetime', 'exact_on' => 'datetime'];
}
