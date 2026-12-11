<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema: model:show lists `rating` hidden, with a `decimal:2` cast on a `numeric(10,4)` column, which the generator doesn't model exactly, so the column is left out; nothing makes it visible, so the model's JSON doesn't need it. */
class Bevor extends Model
{
    public $timestamps = false;

    protected $casts = ['rating' => 'decimal:2'];

    protected $hidden = ['rating'];
}
