<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `getArrayableAppends()`, so which appended attributes its JSON has isn't provable from its source. */
class Gorget extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected function getArrayableAppends()
    {
        return [];
    }
}
