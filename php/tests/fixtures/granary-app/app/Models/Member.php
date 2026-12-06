<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Member extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return ['joined_at' => 'datetime'];
    }

    public function packets(): HasMany
    {
        return $this->hasMany(Packet::class);
    }
}
