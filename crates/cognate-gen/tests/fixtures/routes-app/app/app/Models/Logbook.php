<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** The rows of buoys in the reporting database, whatever the current connection is. */
class Logbook extends Model
{
    protected $table = 'buoys';

    protected $connection = 'reporting';

    protected $guarded = [];

    /** Both models have the reporting connection: PHP reads the relation there. */
    public function above(): BelongsTo
    {
        return $this->belongsTo(Logbook::class, 'barge_id');
    }

    public function below(): HasMany
    {
        return $this->hasMany(Logbook::class, 'barge_id');
    }

    /** Every row of the same barge, this one too. A row without a barge has none. */
    public function beside(): HasMany
    {
        return $this->hasMany(Logbook::class, 'barge_id', 'barge_id');
    }
}
