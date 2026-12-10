<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Database\Eloquent\Relations\HasOne;
use Illuminate\Database\Eloquent\Relations\MorphMany;
use Illuminate\Database\Eloquent\Relations\MorphOne;

/** In the tenant's schema, listed by model:show: each relation is keyed on a column the related model leaves out (`Scabbard`, `Tassel`). */
class Sword extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function scabbard(): HasOne
    {
        return $this->hasOne(Scabbard::class);
    }

    public function scabbards(): HasMany
    {
        return $this->hasMany(Scabbard::class);
    }

    public function tassel(): MorphOne
    {
        return $this->morphOne(Tassel::class, 'tasselable');
    }

    public function tassels(): MorphMany
    {
        return $this->morphMany(Tassel::class, 'tasselable');
    }
}
