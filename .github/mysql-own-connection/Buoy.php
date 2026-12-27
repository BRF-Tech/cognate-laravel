<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;
use Illuminate\Database\Eloquent\Relations\HasMany;

/** The buoys of the application's own database, in a tenant too. */
class Buoy extends Model
{
    public $timestamps = false;

    protected $connection = 'mysql';

    protected $fillable = ['name', 'buoy_id'];

    public function above(): BelongsTo
    {
        return $this->belongsTo(Buoy::class, 'buoy_id');
    }

    public function below(): HasMany
    {
        return $this->hasMany(Buoy::class, 'buoy_id');
    }
}
