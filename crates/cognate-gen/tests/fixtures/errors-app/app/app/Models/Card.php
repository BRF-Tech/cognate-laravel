<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A hashed column PHP serializes, and a `$hidden` one it leaves out. */
class Card extends Model
{
    protected $guarded = [];

    protected $hidden = ['code'];

    protected function casts(): array
    {
        return [
            'pin' => 'hashed',
            'code' => 'hashed',
        ];
    }
}
