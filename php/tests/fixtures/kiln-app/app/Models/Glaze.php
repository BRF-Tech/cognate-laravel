<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/**
 * A glaze of the kiln's shelf: its code, the batch it was mixed in (none for a sample) and the
 * cone it fires at.
 */
class Glaze extends Model
{
    protected $fillable = ['batch', 'cone'];

    protected $casts = [
        'retired' => 'boolean',
    ];
}
