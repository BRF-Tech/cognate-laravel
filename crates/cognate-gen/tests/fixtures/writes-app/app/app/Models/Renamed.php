<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Another column for `updated_at`, on a table that has both. */
class Renamed extends Model
{
    public const UPDATED_AT = 'changed_at';

    protected $guarded = [];
}
