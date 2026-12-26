<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class ShownPoster extends Model
{
    public $timestamps = false;

    protected $table = 'posters';

    public function getIdAttribute($value)
    {
        return $value + 1000;
    }
}
