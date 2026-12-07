<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** One crossing of a ferry line: the port it calls at and how long it takes. */
class Crossing extends Model
{
    protected $fillable = ['ferry_id', 'port', 'minutes', 'position', 'extras'];

    protected function casts(): array
    {
        return ['extras' => 'array'];
    }
}
