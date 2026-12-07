<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** A quay of the harbour. */
class Quay extends Model
{
    protected $fillable = ['name', 'code'];

    public function moorings(): HasMany
    {
        return $this->hasMany(Mooring::class);
    }
}
