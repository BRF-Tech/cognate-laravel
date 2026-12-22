<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Turns its timestamps off in a method. */
class Switched extends Model
{
    protected $guarded = [];

    public function quiet(): static
    {
        $this->timestamps = false;

        return $this;
    }
}
