<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A reader with a card. */
class Patron extends Model
{
    protected $fillable = ['name', 'librarian_id'];
}
