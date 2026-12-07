<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

class Visit extends Model
{
    protected $guarded = [];

    protected $hidden = ['stamp'];

    protected function casts(): array
    {
        return ['stamp' => 'encrypted', 'meta' => 'array'];
    }

    public function permit(): BelongsTo
    {
        return $this->belongsTo(Permit::class);
    }

    public function holder(): BelongsTo
    {
        return $this->belongsTo(Holder::class);
    }
}
