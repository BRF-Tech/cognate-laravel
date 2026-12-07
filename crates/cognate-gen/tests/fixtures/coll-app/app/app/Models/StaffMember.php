<?php

namespace App\Models;

use Illuminate\Foundation\Auth\User as Authenticatable;

class StaffMember extends Authenticatable
{
    protected $guarded = [];

    protected $hidden = ['password'];
}
