<?php

namespace App\Models;

use App\Models\Concerns\Discards;
use Illuminate\Database\Eloquent\Model;

/** Soft-deleted through an app trait (`Discards` uses `SoftDeletes`). */
class Droplet extends Model
{
    use Discards;

    protected $guarded = [];
}
