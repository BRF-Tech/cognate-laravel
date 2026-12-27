<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;
use Illuminate\Database\Eloquent\Relations\HasOne;

/** The rows of buoys, without the observer. */
class Twin extends Model
{
    protected $table = 'buoys';

    protected $guarded = [];

    /** Every row of the same barge, this one too. A row without a barge has none. */
    public function beside(): HasMany
    {
        return $this->hasMany(Twin::class, 'barge_id', 'barge_id');
    }

    /** The first row of the same slot, this one too. */
    public function alike(): HasOne
    {
        return $this->hasOne(Twin::class, 'slot', 'slot');
    }

    public function moored(): BelongsTo
    {
        return $this->belongsTo(Twin::class, 'slot', 'name');
    }

    public function owner(): BelongsTo
    {
        return $this->belongsTo(Twin::class, 'barge_id');
    }
}
