<?php

namespace App\Models\Concerns;

use Illuminate\Database\Eloquent\SoftDeletes;

/** An app trait that soft-deletes the model using it. */
trait Discards
{
    use SoftDeletes;
}
