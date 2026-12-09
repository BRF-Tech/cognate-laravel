<?php

namespace App\Models;

use App\Models\Concerns\HasLayerCasts;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema: `layers` (jsonb) has the `array` cast from a trait's casts(). */
class Mural extends Model
{
    use HasLayerCasts;

    protected $guarded = [];
}
