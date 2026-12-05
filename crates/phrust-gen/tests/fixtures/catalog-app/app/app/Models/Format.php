<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A lending format in the catalog, kept in line with the modules that register one. */
class Format extends Model
{
    protected $fillable = ['key', 'label', 'revision', 'meta', 'active'];

    protected function casts(): array
    {
        return [
            'meta' => 'array',
            'active' => 'boolean',
        ];
    }
}
