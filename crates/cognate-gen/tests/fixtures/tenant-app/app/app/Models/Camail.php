<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): `$hidden` is a hooked property, whose value a get hook computes. */
class Camail extends Model
{
    public $timestamps = false;

    protected array $hidden {
        get => ['code'];
    }
}
