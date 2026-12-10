<?php

namespace App\Models;

use App\Models\Concerns\Sheathed;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema, model:show listing `id`, `label` and `level`: it uses a trait of the app's own, so its cast set isn't provable and `created_at` and `updated_at`, which Eloquent stamps on its writes, are left out. */
class Couter extends Model
{
    use Sheathed;

    protected $guarded = [];
}
