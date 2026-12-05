<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A mooring along a quay. */
class Mooring extends Model
{
    protected $fillable = ['quay_id', 'code', 'label', 'depth_m', 'gear', 'active'];

    protected function casts(): array
    {
        return [
            'gear' => 'array',
            'active' => 'boolean',
        ];
    }
}
