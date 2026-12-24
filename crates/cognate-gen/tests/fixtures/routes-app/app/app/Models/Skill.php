<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Skill extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function bands()
    {
        return $this->belongsToMany(Band::class);
    }
}
