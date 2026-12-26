<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Database\Eloquent\Relations\BelongsTo;

// The setting as Eloquent has it.
class SnakeNames extends Model
{
    public static $snakeAttributes = true;

    public $timestamps = false;

    protected $table = 'tags';

    public function heldLantern(): BelongsTo
    {
        return $this->belongsTo(Lantern::class, 'lantern_id');
    }
}
