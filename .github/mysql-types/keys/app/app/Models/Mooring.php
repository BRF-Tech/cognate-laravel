<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Concerns\HasUuids;
use Illuminate\Database\Eloquent\Model;

class Mooring extends Model
{
    public $timestamps = false;

    protected $table = 'moorings';

    use HasUuids;

    protected $fillable = ['name', 'other'];
}
