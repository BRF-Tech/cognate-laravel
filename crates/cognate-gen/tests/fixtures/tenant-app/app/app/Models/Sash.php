<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `getArrayableAttributes()`, so which columns its JSON has isn't provable from its source. */
class Sash extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected function getArrayableAttributes()
    {
        return array_diff_key(parent::getArrayableAttributes(), ['code' => true]);
    }
}
