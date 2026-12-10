<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** Its own `toArray()` builds its JSON. */
class Corbel extends Model
{
    protected $guarded = [];

    public $timestamps = false;

    public function toArray(): array
    {
        return ['gloss' => $this->gloss];
    }
}
