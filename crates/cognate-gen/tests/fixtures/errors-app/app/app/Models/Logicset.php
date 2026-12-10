<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A model model:show reported no attributes for, whose `casts()` computes its array. */
class Logicset extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        if (config('app.legacy_days')) {
            return ['lstamp' => 'date'];
        }

        return [
            'lstamp' => 'datetime',
        ];
    }
}
