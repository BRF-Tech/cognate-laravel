<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Stancl\Tenancy\Database\Concerns\BelongsToTenant;

/** A global scope added by a package trait (`BelongsToTenant` adds `TenantScope`). */
class Tenantlet extends Model
{
    use BelongsToTenant;

    protected $guarded = [];
}
