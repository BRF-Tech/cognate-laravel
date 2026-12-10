<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): `pin` is in its literal `$hidden`, so PHP's JSON leaves it out. */
class Veil extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected $hidden = ['pin'];
}
