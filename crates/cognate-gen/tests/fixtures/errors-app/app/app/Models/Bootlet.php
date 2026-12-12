<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Boot;
use Illuminate\Database\Eloquent\Model;

/** A global scope added by a static method marked `#[Boot]`. */
class Bootlet extends Model
{
    protected $guarded = [];

    #[Boot]
    protected static function keepLive(): void
    {
        static::addGlobalScope('live', fn ($query) => $query->where('live', 1));
    }
}
