<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Attributes\Appends;
use Illuminate\Database\Eloquent\Model;

/** In the tenant's schema (model:show reported no attributes): Laravel 13's `#[Appends]` appends the `badge` accessor to its JSON, as a literal `$appends` does. */
#[Appends(['badge'])]
class Coif extends Model
{
    public $timestamps = false;

    public function getBadgeAttribute(): string
    {
        return strtoupper((string) $this->label);
    }
}
