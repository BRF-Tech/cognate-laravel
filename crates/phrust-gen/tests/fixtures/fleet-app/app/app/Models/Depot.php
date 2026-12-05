<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A depot; `slots` is null while its capacity isn't counted. */
class Depot extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'slots' => 'integer',
        ];
    }
}
