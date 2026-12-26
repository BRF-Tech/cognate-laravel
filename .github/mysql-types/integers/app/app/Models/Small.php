<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Small extends Model
{
    protected $table = 'smalls';

    public $timestamps = false;

    protected $fillable = ['name', 'stock', 'part_id'];
}
