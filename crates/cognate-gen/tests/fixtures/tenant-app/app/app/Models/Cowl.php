<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it overrides `getVisible()`, so which columns its JSON has isn't provable from its source. */
class Cowl extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function getVisible()
    {
        return ['id', 'label'];
    }
}
