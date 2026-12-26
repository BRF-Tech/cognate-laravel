<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Gauge extends Model
{
    protected $table = 'gauges';

    public $timestamps = false;

    protected $fillable = ['kind', 'ti', 'tu', 'si', 'su', 'mi', 'mu', 'i', 'iu', 'b', 'bu'];
}
