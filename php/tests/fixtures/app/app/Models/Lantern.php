<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * Its central and tenant tables have as many columns, not the same ones, and nothing names the
 * model's side: cognate-facts keeps the central columns (a tie goes to central) and warns.
 * Route model binding queries `code` (a literal route key).
 */
class Lantern extends Model
{
    public function getRouteKeyName(): string
    {
        return 'code';
    }
}
