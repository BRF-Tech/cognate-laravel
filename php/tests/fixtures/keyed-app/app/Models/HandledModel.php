<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** An app parent class: every model extending it binds by its handle. */
abstract class HandledModel extends Model
{
    public function getRouteKeyName(): string
    {
        return 'handle';
    }
}
