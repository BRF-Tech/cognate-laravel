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

    public function moorings()
    {
        return $this->hasMany(Anchor::class)->orderByDesc('name');
    }

    public function crews()
    {
        return $this->hasMany(Crew::class);
    }

    public function ports()
    {
        return $this->belongsToMany(Port::class);
    }
}
