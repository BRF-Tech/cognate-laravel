<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Lantern extends Model
{
    protected $fillable = ['name', 'active', 'spare', 'payload', 'lit_at'];

    protected $casts = ['active' => 'boolean', 'spare' => 'boolean', 'payload' => 'array', 'lit_at' => 'datetime'];

    public function tides(): HasMany
    {
        return $this->hasMany(Tide::class, 'name', 'name');
    }
}
