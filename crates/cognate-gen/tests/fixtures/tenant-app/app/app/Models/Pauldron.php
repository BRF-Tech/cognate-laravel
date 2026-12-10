<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Connection;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema, model:show listing every column: `#[Connection]` names the connection PHP reads it on, which the generator doesn't read, so PHP keeps the model. */
#[Connection('archive')]
class Pauldron extends Model
{
    public $timestamps = false;
}
