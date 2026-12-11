<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Visible;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): Laravel 13's `#[Visible]` shows only `id` and `label`, as a literal `$visible` does. */
#[Visible(['id', 'label'])]
class Jupon extends Model
{
    public $timestamps = false;
}
