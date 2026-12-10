<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Fillable;
use Illuminate\Database\Eloquent\Attributes\Guarded;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): `#[Fillable]` and `#[Guarded]` set only what mass assignment reads, so its cast set and visibility stay provable. */
#[Fillable(['label', 'weight'])]
#[Guarded(['id'])]
class Bracer extends Model
{
    public $timestamps = false;
}
