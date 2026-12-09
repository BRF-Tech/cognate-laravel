<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * Its table is in both the central and the tenant migrations, and nothing names the model's side:
 * cognate-facts keeps the tenant columns (more of them) and warns about the difference.
 */
class Glyph extends Model
{
    protected $casts = [
        'inked_at' => 'datetime',
    ];
}
