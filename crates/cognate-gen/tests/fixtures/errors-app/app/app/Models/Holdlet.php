<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** A parent with a hasMany to each model a global scope (or `SoftDeletes`) filters. */
class Holdlet extends Model
{
    protected $guarded = [];

    public function trashlets(): HasMany
    {
        return $this->hasMany(Trashlet::class);
    }

    public function binlets(): HasMany
    {
        return $this->hasMany(Binlet::class);
    }

    public function heaplets(): HasMany
    {
        return $this->hasMany(Heaplet::class);
    }

    public function droplets(): HasMany
    {
        return $this->hasMany(Droplet::class);
    }

    public function sievelets(): HasMany
    {
        return $this->hasMany(Sievelet::class);
    }

    public function sluicelets(): HasMany
    {
        return $this->hasMany(Sluicelet::class);
    }

    public function scopelets(): HasMany
    {
        return $this->hasMany(Scopelet::class);
    }

    public function tracelets(): HasMany
    {
        return $this->hasMany(Tracelet::class);
    }

    public function tenantlets(): HasMany
    {
        return $this->hasMany(Tenantlet::class);
    }

    public function bootlets(): HasMany
    {
        return $this->hasMany(Bootlet::class);
    }

    public function pondlets(): HasMany
    {
        return $this->hasMany(Pondlet::class);
    }

    public function traitscopelets(): HasMany
    {
        return $this->hasMany(Traitscopelet::class);
    }
}
