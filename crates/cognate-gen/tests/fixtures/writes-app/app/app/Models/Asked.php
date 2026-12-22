<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Decides on its timestamps at run time. */
class Asked extends Model
{
    protected $guarded = [];

    public function usesTimestamps(): bool
    {
        return $this->hits > 100;
    }
}
