<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Meter extends Model
{
    protected $table = 'gauges';

    public $timestamps = false;

    protected $fillable = ['kind', 'ti', 'tu', 'si', 'su', 'mi', 'mu', 'i', 'iu', 'b', 'bu'];

    protected $casts = ['ti' => 'integer', 'tu' => 'integer', 'si' => 'integer', 'su' => 'integer', 'mi' => 'integer', 'mu' => 'integer', 'i' => 'integer', 'iu' => 'integer', 'b' => 'integer', 'bu' => 'integer'];
}
