<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A line of the harbour's logbook. */
class LogLine extends Model
{
    protected $fillable = ['kind', 'subject', 'subject_id', 'changes'];

    protected function casts(): array
    {
        return [
            'changes' => 'array',
        ];
    }
}
