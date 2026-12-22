<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** No `updated_at`. */
class Undated extends Model
{
    public const UPDATED_AT = null;

    protected $guarded = [];
}
