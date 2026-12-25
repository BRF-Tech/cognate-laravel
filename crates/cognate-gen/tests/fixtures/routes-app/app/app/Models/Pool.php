<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Pool extends Model
{
    protected $guarded = [];

    public $timestamps = false;

    public function gifts()
    {
        return $this->hasMany(Gift::class);
    }
}
