<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

/** The rows of the same table in the database that is current: a tenant's in a tenant. */
class Raft extends Model
{
    public $timestamps = false;

    protected $table = 'buoys';

    protected $fillable = ['name', 'buoy_id'];

    public function above(): BelongsTo
    {
        return $this->belongsTo(Buoy::class, 'buoy_id');
    }
}
