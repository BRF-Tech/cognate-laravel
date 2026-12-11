<?php

namespace App\Models;

use App\Models\Concerns\ScopedLive;
use Illuminate\Database\Eloquent\Model;

/** A global scope class named by `#[ScopedBy]` on an app trait (`ScopedLive`). */
class Traitscopelet extends Model
{
    use ScopedLive;

    protected $guarded = [];
}
