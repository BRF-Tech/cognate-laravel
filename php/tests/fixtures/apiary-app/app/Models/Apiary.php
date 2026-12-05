<?php

namespace App\Models;

use Stancl\Tenancy\Contracts\TenantWithDatabase;
use Stancl\Tenancy\Database\Concerns\HasDatabase;
use Stancl\Tenancy\Database\Models\Tenant as BaseTenant;

/** An apiary: a stancl/tenancy tenant whose hives live in its own schema (tenant_<key>). */
class Apiary extends BaseTenant implements TenantWithDatabase
{
    use HasDatabase;

    protected $table = 'tenants';
}
