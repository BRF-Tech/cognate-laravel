<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema: `layers` (jsonb) has the `array` cast only in the model's own `$casts`. */
class Sketch extends Model
{
    protected $guarded = [];

    protected $casts = [
        'layers' => 'array',
    ];
}
