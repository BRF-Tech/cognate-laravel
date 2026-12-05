<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema. */
class AccessKey extends Model
{
    protected $casts = ['revoked_at' => 'datetime', 'last_used_at' => 'datetime'];
}
