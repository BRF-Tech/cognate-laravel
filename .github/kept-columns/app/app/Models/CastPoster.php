<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Casts\Attribute;
use Illuminate\Database\Eloquent\Model;

class CastPoster extends Model
{
    public $timestamps = false;

    protected $table = 'posters';

    protected function id(): Attribute
    {
        return Attribute::make(get: fn ($value) => $value + 1000);
    }
}
