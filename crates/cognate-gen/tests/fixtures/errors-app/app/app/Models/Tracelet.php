<?php

namespace App\Models;

use App\Models\Concerns\LiveOnly;
use Illuminate\Database\Eloquent\Model;

/** A global scope added by an app trait's boot method (`LiveOnly`). */
class Tracelet extends Model
{
    use LiveOnly;

    protected $guarded = [];
}
