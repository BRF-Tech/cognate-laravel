<?php

namespace App\Models;

use Stancl\Tenancy\Database\Models\Tenant as BaseTenant;

class Workspace extends BaseTenant
{
    protected $table = 'tenants';
}
