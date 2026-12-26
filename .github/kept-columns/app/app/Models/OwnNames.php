<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

// PHP's JSON has the relation's own name.
class OwnNames extends Model
{
    public static $snakeAttributes = false;

    public $timestamps = false;

    protected $table = 'tags';

    public function heldLantern(): BelongsTo
    {
        return $this->belongsTo(Lantern::class, 'lantern_id');
    }
}
