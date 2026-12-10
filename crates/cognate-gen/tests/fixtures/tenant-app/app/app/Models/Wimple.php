<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): its `$hidden` is a class constant, not a literal array, so which columns its JSON has can't be read from its source. */
class Wimple extends Model
{
    public const SECRET = ['code'];

    public $timestamps = false;

    protected $guarded = [];

    protected $hidden = self::SECRET;
}
