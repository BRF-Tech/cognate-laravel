<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** A model model:show reported no attributes for, whose casts change at run time. */
class Mergeset extends Model
{
    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'mstamp' => 'datetime',
        ];
    }

    public function asDay(): static
    {
        $this->mergeCasts(['mstamp' => 'date']);

        return $this;
    }
}
