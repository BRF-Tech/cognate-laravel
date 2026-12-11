<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\SoftDeletes;

/** An app base model that soft-deletes every model extending it. */
abstract class TrashBase extends Model
{
    use SoftDeletes;

    protected $guarded = [];
}
