<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * Names the central connection itself: cognate-facts keeps its central columns although the
 * tenant table of the same name has more.
 */
class Rune extends Model
{
    protected $connection = 'central';
}
