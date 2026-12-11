<?php

namespace App\Models;

use App\Models\Concerns\RoutesByTag;
use Illuminate\Database\Eloquent\Model;

/** Binds by its tag, from a trait. */
class Ribbon extends Model
{
    use RoutesByTag;

    protected $fillable = ['tag', 'label'];
}
