<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Band extends Model
{
    protected $guarded = [];

    protected $casts = ['formed_on' => 'date'];

    public function skills()
    {
        return $this->belongsToMany(Skill::class);
    }

    public function trainings()
    {
        return $this->belongsToMany(Skill::class, 'trainings')->withTimestamps();
    }
}
