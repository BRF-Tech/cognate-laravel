<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A light or buoy of the harbour, kept in line with the list the harbour publishes. */
class Beacon extends Model
{
    protected $fillable = ['key', 'title', 'revision', 'signal', 'lit'];

    protected function casts(): array
    {
        return [
            'signal' => 'array',
            'lit' => 'boolean',
        ];
    }
}
