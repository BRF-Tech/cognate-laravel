<?php

namespace App\Models;

use App\Models\Concerns\ShoutsHandle;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): an app trait declares an accessor on `handle`, which the model's own class doesn't, so its cast set isn't provable. */
class Quill extends Model
{
    use ShoutsHandle;

    public $timestamps = false;

    protected $guarded = [];
}
