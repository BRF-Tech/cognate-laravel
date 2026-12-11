<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `getArrayableRelations()`, so which loaded relations its JSON has isn't provable from its source. */
class Pennon extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected function getArrayableRelations()
    {
        return [];
    }
}
