<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Crew extends Model
{
    public function kegs(): HasMany
    {
        return $this->hasMany(Keg::class);
    }

    public function casks(): HasMany
    {
        return $this->hasMany(Cask::class);
    }
}
