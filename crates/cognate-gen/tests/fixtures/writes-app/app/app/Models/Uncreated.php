<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** No `created_at`. */
class Uncreated extends Model
{
    public const CREATED_AT = null;

    protected $guarded = [];
}
