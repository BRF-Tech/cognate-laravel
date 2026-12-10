<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema. Its digest is `$hidden`: left out of its JSON, still queried. */
class AccessKey extends Model
{
    protected $hidden = ['digest'];

    protected $casts = ['revoked_at' => 'datetime', 'last_used_at' => 'datetime'];
}
