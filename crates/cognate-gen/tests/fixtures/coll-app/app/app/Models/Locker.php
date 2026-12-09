<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Locker extends Model
{
    protected $guarded = [];

    protected $hidden = ['contents'];

    protected function casts(): array
    {
        return ['contents' => 'collection'];
    }
}
