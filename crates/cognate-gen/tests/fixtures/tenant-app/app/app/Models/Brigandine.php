<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Table;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): `#[Table]` sets the key's type and turns incrementing off, which changes the key's cast. */
#[Table(keyType: 'string', incrementing: false)]
class Brigandine extends Model
{
    public $timestamps = false;
}
