<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\BelongsToMany;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Database\Eloquent\SoftDeletes;

class Boat extends Model
{
    use SoftDeletes;

    protected $fillable = ['name', 'berth', 'active', 'sailed_at', 'quay_id'];

    protected $casts = ['active' => 'boolean', 'sailed_at' => 'datetime'];

    public function hands(): HasMany
    {
        return $this->hasMany(Hand::class);
    }

    public function quay(): BelongsTo
    {
        return $this->belongsTo(Quay::class);
    }

    public function routes(): BelongsToMany
    {
        return $this->belongsToMany(Quay::class, 'boat_quay');
    }
}
