<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Birth extends Model
{
    public $timestamps = false;

    protected $table = 'births';

    protected $fillable = ['name', 'day', 'born'];

    protected $casts = ['day' => 'date', 'born' => 'date'];
}
