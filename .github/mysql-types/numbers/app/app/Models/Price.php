<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Price extends Model
{
    public $timestamps = false;

    protected $table = 'prices';

    protected $fillable = ['name', 'raw', 'fixed', 'big'];

    protected $casts = ['fixed' => 'decimal:2'];
}
