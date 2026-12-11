<?php

namespace App\Models;

use App\Models\Concerns\SoftDeletes;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): an app trait named like Eloquent's `SoftDeletes` merges a cast, so the model's cast set isn't provable. */
class Ledger extends Model
{
    use SoftDeletes;

    public $timestamps = false;

    protected $guarded = [];
}
