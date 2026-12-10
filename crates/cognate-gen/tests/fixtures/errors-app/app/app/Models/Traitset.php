<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Vendor\Stamps\HasStamps;

/** A model model:show reported no attributes for, built from a trait outside the app. */
class Traitset extends Model
{
    use HasStamps;

    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'tstamp' => 'datetime',
        ];
    }
}
