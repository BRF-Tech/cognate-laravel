<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

class Keg extends Model
{
    protected $fillable = ['name', 'kind', 'qty', 'ok', 'due', 'pin'];

    protected $hidden = ['pin'];

    public function cask(): \Illuminate\Database\Eloquent\Relations\BelongsTo
    {
        return $this->belongsTo(Cask::class);
    }

    protected function casts(): array
    {
        return ['ok' => 'boolean', 'due' => 'datetime'];
    }
}
