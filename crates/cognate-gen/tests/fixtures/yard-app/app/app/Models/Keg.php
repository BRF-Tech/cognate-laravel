<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Keg extends Model
{
    protected $fillable = ['name', 'kind', 'qty', 'ok', 'due', 'opts', 'pin'];

    protected $hidden = ['pin'];

    protected function casts(): array
    {
        return ['ok' => 'boolean', 'due' => 'datetime', 'opts' => 'array'];
    }

    public function taps(): HasMany
    {
        return $this->hasMany(Tap::class);
    }
}
