<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): the key `id` (bigint) has the `string` cast in the model's own `$casts`, not modelled exactly on the key's type. */
class Spindle extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected $casts = [
        'id' => 'string',
    ];
}
