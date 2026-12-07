<?php

namespace App\Models;

use Stancl\Tenancy\Database\Models\Tenant as BaseTenant;

/** A campus: a tenant with a schema of its own. */
class Campus extends BaseTenant
{
    protected $table = 'tenants';
}
