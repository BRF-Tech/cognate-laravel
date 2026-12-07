<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/** One try at telling a partner about a paid invoice, and what the partner answered. */
class PartnerNotice extends Model
{
    protected $guarded = [];

    public function partner(): BelongsTo
    {
        return $this->belongsTo(Partner::class);
    }

    protected function casts(): array
    {
        return [
            'try_no' => 'integer',
            'http_code' => 'integer',
            'acknowledged_at' => 'datetime',
            'retry_after' => 'datetime',
        ];
    }
}
