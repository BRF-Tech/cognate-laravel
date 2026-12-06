<?php

namespace App\Models;

use Stancl\Tenancy\Contracts\TenantWithDatabase;
use Stancl\Tenancy\Database\Concerns\HasDatabase;
use Stancl\Tenancy\Database\Models\Tenant as BaseTenant;

/** A herbarium: a stancl/tenancy tenant whose sheets live in its own schema (tenant_<key>). */
class Herbarium extends BaseTenant implements TenantWithDatabase
{
    use HasDatabase;

    protected $table = 'tenants';
}
