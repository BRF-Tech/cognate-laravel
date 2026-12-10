<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\WithoutTimestamps;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): `#[WithoutTimestamps]` turns the timestamps and their `datetime` casts off. */
#[WithoutTimestamps]
class Surcoat extends Model
{
}
