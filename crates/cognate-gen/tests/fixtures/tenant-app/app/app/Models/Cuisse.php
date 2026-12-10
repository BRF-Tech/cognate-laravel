<?php

namespace App\Models;

use App\Policies\PlatePolicy;
use Illuminate\Database\Eloquent\Attributes\UsePolicy;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema, model:show listing every column: `#[UsePolicy]` names a policy other than the one the naming convention picks, which the generator doesn't read, so PHP keeps the model. */
#[UsePolicy(PlatePolicy::class)]
class Cuisse extends Model
{
    public $timestamps = false;
}
