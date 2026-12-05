<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A beekeeper's note, in the apiary's schema only: outside the tenant the table doesn't exist. */
class Note extends Model
{
    protected $fillable = ['text'];
}
