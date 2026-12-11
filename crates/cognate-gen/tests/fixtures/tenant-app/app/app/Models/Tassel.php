<?php

namespace App\Models;

use App\Models\Concerns\Sheathed;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\MorphTo;

/** In the tenant's schema, model:show listing `id` and `label`: it uses a trait of the app's own, so its cast set isn't provable and `tasselable_type`/`tasselable_id` are left out, the columns of `tasselable()`. */
class Tassel extends Model
{
    use Sheathed;

    public $timestamps = false;

    protected $guarded = [];

    public function tasselable(): MorphTo
    {
        return $this->morphTo();
    }
}
