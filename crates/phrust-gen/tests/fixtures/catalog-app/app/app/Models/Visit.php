<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** One visit of a reader to the reading room. */
class Visit extends Model
{
    protected $fillable = ['patron_id', 'librarian_id', 'pages'];
}
