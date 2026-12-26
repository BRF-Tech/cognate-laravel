<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class Lease extends Model
{
    public $timestamps = false;

    protected $fillable = ['name', 'until'];

    protected $casts = ['until' => 'date'];
}
