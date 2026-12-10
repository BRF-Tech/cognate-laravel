<?php

namespace App\Models;

/** In the tenant's schema (model:show reported no attributes): it extends the app's `BaseRecord`, not Eloquent's `Model`, so its cast set isn't provable, though its own cast is exact (`integer` on `integer`). */
class Bin extends BaseRecord
{
    protected $casts = [
        'weight' => 'integer',
    ];
}
