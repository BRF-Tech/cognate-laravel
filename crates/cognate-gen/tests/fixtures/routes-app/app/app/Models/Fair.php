<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Fair extends Model
{
    protected $guarded = [];

    public $timestamps = false;

    public function pool()
    {
        return $this->belongsTo(Pool::class);
    }

    public function rolls()
    {
        return $this->hasMany(Roll::class);
    }
}
