<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Casts\AsArrayObject;
use Illuminate\Database\Eloquent\Casts\AsCollection;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsToMany;

class Port extends Model
{
    protected $guarded = [];


    public function berths(): \Illuminate\Database\Eloquent\Relations\HasMany
    {
        return $this->hasMany(Berth::class);
    }
    public function flags(): BelongsToMany
    {
        return $this->belongsToMany(Flag::class);
    }

    public function ranked(): BelongsToMany
    {
        return $this->belongsToMany(Flag::class)->withPivot('rank')->withTimestamps();
    }

    public function named(): BelongsToMany
    {
        return $this->belongsToMany(Flag::class)->as('link')->withPivot('rank');
    }
}
