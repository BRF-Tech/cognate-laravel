<?php

namespace App\Models;

use App\Enums\MeterMode;
use Illuminate\Database\Eloquent\Model;

/**
 * In the tenant's schema (model:show reported no attributes): casts its own `casts()` declares
 * that the generator doesn't model exactly on their columns' types (`float` on `numeric(8,2)`,
 * `decimal:2` on `numeric(8,3)`, `string` on an integer, `boolean` on an integer, `datetime` on
 * text, `array` on text, a string-backed enum, `object`, `timestamp`), and one it does
 * (`caption`). The model leaves out each column of the first kind.
 */
class Meter extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'reading' => 'float',
            'ballast' => 'decimal:2',
            'code' => 'string',
            'latched' => 'boolean',
            'stamp' => 'datetime',
            'remarks' => 'array',
            'mode' => MeterMode::class,
            'opts' => 'object',
            'seen' => 'timestamp',
            'caption' => 'string',
        ];
    }
}
