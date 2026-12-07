<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A boat kept in the harbour. */
class Hull extends Model
{
    protected $fillable = ['name', 'rig', 'specs'];

    protected function casts(): array
    {
        return [
            'specs' => 'array',
        ];
    }
}
