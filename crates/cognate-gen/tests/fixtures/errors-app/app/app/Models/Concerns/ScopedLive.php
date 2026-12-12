<?php

namespace App\Models\Concerns;

use App\Models\Scopes\LiveScope;
use Illuminate\Database\Eloquent\Attributes\ScopedBy;

/** An app trait that names a global scope class with `#[ScopedBy]`. */
#[ScopedBy([LiveScope::class])]
trait ScopedLive
{
}
