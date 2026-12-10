<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** In the tenant's schema, listed by model:show: its `shrouds` relation loads `Shroud`, which overrides `getHidden()`. */
class Rack extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function shrouds(): HasMany
    {
        return $this->hasMany(Shroud::class);
    }
}
