<?php

namespace App\Models;

use App\Models\Concerns\Stamps;
use Illuminate\Database\Eloquent\Model;

/** A trait of it registers a listener in its boot method. */
class ByTrait extends Model
{
    use Stamps;
}
