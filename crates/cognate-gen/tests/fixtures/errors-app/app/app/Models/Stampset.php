<?php

namespace App\Models;

use App\Models\Concerns\SetsBstamp;
use Illuminate\Database\Eloquent\Model;

/**
 * A model model:show reported no attributes for: its own literal `casts()` decides a time
 * column's status (`astamp` is a date), unless a trait sets it through a mutator (`bstamp`).
 */
class Stampset extends Model
{
    use SetsBstamp;

    protected $guarded = [];

    protected function casts(): array
    {
        return [
            'astamp' => 'datetime',
            'bstamp' => 'datetime',
        ];
    }
}
