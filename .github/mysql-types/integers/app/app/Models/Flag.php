<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Flag extends Model
{
    protected $table = 'flags';

    protected $fillable = ['name', 'active', 'maybe', 'raw', 'wide'];

    protected $casts = ['active' => 'boolean', 'maybe' => 'bool', 'wide' => 'boolean'];
}
