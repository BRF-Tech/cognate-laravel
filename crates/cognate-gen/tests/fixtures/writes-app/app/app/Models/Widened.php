<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Adds a fillable key at run time. */
class Widened extends Model
{
    protected $fillable = ['label'];

    public function widen(): static
    {
        return $this->mergeFillable(['rank']);
    }
}
