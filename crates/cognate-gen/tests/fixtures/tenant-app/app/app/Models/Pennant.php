<?php

namespace App\Models;

use App\Enums\MeterMode as Tone;
use Illuminate\Database\Eloquent\Model;

/** Central: model:show lists `tone` with its enum cast by the enum's full name; the model's own `casts()` names it through an aliased import. */
class Pennant extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'tone' => Tone::class,
        ];
    }
}
