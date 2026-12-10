<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * Central, and a model model:show reported no attributes for: its own literal `casts()` casts
 * `sighted_at` (`timestamp(0) with time zone`) and `logged_at` (`timestamp(0) without time
 * zone`) to `datetime`.
 */
class Reef extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'sighted_at' => 'datetime',
            'logged_at' => 'datetime',
        ];
    }
}
