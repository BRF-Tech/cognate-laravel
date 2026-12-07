<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Which depot a sorted parcel goes through. */
class Routing extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'parcel_ref' => 'integer',
            'depot_ref' => 'integer',
        ];
    }
}
