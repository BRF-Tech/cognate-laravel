<?php

namespace App\Models;

use App\Models\Concerns\RoutesByHandle;
use Illuminate\Database\Eloquent\Model;

/**
 * Names the central connection itself: cognate-facts keeps its central columns although the
 * tenant table of the same name has more. Its route key comes from a trait.
 */
class Rune extends Model
{
    use RoutesByHandle;

    protected $connection = 'central';
}
