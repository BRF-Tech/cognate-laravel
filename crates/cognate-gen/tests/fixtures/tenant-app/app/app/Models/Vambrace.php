<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Unguarded;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): `#[Unguarded]` sets only what mass assignment reads, so its cast set and visibility stay provable. */
#[Unguarded]
class Vambrace extends Model
{
    public $timestamps = false;
}
