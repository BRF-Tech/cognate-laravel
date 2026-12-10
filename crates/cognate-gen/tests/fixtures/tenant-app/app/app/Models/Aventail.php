<?php

namespace App\Models;

use App\Attributes\Audited;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): it carries the app's own `#[Audited]` attribute. */
#[Audited]
class Aventail extends Model
{
    public $timestamps = false;
}
