<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Central: `noted_at` is a `timestamp(0) with time zone` column a migration adds with DB::statement. */
class Tidemark extends Model
{
    protected $guarded = [];

    protected $casts = [
        'noted_at' => 'datetime',
    ];
}
