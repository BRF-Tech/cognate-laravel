<?php

namespace App\Models;

use App\Models\Scopes\LiveScope;
use Illuminate\Database\Eloquent\Attributes\ScopedBy;
use Illuminate\Database\Eloquent\Model;

/** A global scope class named by `#[ScopedBy]`. */
#[ScopedBy([LiveScope::class])]
class Scopelet extends Model
{
    protected $guarded = [];
}
