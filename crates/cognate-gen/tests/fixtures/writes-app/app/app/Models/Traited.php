<?php

namespace App\Models;

use App\Models\Concerns\Timeless;
use Illuminate\Database\Eloquent\Model;

/** No timestamps, by a trait of the app's. */
class Traited extends Model
{
    use Timeless;

    protected $guarded = [];
}
