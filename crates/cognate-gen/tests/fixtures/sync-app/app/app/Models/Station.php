<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A weather station on the greenhouse; its observer notes when one appears or moves. */
class Station extends Model
{
    protected $fillable = ['slug', 'label', 'elevation_m', 'settings', 'calibrated'];

    protected function casts(): array
    {
        return [
            'settings' => 'array',
            'calibrated' => 'boolean',
        ];
    }
}
