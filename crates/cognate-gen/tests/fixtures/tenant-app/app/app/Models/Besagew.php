<?php

namespace App\Models;

use App\Models\Concerns\Sheathed;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema, model:show listing `code` and `label`: keyed on `code`, it uses a trait of the app's own, so its cast set isn't provable and its `id` column, not its key, is left out. */
class Besagew extends Model
{
    use Sheathed;

    protected $primaryKey = 'code';

    protected $keyType = 'string';

    public $incrementing = false;

    public $timestamps = false;
}
