<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

class LedgerLine extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'diff' => 'array',
        ];
    }
}
