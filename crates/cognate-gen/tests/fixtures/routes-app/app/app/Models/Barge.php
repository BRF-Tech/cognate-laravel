<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Barge extends Model
{
    protected $guarded = [];

    public function anchors()
    {
        return $this->hasMany(Anchor::class);
    }
}
