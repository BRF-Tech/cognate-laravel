<?php

namespace App\Models;

use App\Enums\ParcelState;
use Illuminate\Database\Eloquent\Model;

class Locket extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'state' => ParcelState::class,
            'was' => ParcelState::class,
            'notes' => 'array',
            'extra' => 'array',
            'opened_at' => 'datetime',
            'closed_at' => 'datetime',
        ];
    }
}
