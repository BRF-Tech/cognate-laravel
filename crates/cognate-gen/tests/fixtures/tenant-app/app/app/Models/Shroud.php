<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `getHidden()`, so which columns its JSON has isn't provable from its source. */
class Shroud extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function getHidden()
    {
        return array_merge(parent::getHidden(), ['code']);
    }
}
