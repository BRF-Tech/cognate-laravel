<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Slab extends Model
{
    protected $table = 'tiles';

    protected $fillable = ['key', 'label'];
}
