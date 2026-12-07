<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A volume on a shelf, listed in the catalog or kept back. */
class Volume extends Model
{
    protected $fillable = ['shelf_id', 'isbn', 'title', 'extra', 'listed'];

    protected function casts(): array
    {
        return [
            'extra' => 'array',
            'listed' => 'boolean',
        ];
    }
}
