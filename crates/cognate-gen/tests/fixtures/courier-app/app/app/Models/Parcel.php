<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Parcel extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function marks(): HasMany
    {
        return $this->hasMany(Mark::class);
    }
}
