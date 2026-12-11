<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\SoftDeletes;

/** Soft-deleted through `SoftDeletes` on its own class, into `binned_at` (`DELETED_AT`). */
class Binlet extends Model
{
    use SoftDeletes;

    public const DELETED_AT = 'binned_at';

    protected $guarded = [];
}
