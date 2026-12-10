<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** `gleam` is appended to the model's JSON; it is computed from `gloss`. */
class Tessel extends Model
{
    protected $guarded = [];

    public $timestamps = false;

    protected $appends = ['gleam'];

    public function getGleamAttribute(): string
    {
        return $this->gloss.'!';
    }
}
