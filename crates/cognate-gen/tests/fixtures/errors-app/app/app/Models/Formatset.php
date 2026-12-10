<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A model model:show reported no attributes for, with its own date format. */
class Formatset extends Model
{
    protected $guarded = [];

    protected $dateFormat = 'Y-m-d H:i:s.u';

    protected function casts(): array
    {
        return [
            'fstamp' => 'datetime',
        ];
    }
}
