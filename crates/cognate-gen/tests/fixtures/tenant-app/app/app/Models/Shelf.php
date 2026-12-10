<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\SoftDeletes;

/**
 * In the tenant's schema (model:show reported no attributes): the dates Eloquent adds, `deleted_at`
 * from `SoftDeletes` and `created_at` and `updated_at` with timestamps on, each on a
 * `timestamp(0)` column. This row proves the casts only: `SoftDeletingScope` isn't modelled.
 */
class Shelf extends Model
{
    use SoftDeletes;

    protected $guarded = [];
}
