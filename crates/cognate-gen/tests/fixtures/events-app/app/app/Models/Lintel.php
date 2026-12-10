<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Every model it reads hides `gloss` from its JSON. */
class Lintel extends Model
{
    protected $guarded = [];

    public $timestamps = false;

    protected static function booted(): void
    {
        static::retrieved(fn (Lintel $lintel) => $lintel->makeHidden('gloss'));
    }
}
