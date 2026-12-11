<?php

namespace App\Models;

use App\Models\Concerns\Sheathed;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/** In the tenant's schema, model:show listing `id` and `label`: it uses a trait of the app's own, so its cast set isn't provable and `sword_id` is left out, the key of `sword()`. */
class Scabbard extends Model
{
    use Sheathed;

    public $timestamps = false;

    protected $guarded = [];

    public function sword(): BelongsTo
    {
        return $this->belongsTo(Sword::class);
    }
}
