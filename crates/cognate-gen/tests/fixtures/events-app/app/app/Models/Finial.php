<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;

/** model:show reported no attributes for this model: `gloss` has an accessor and `gleam` is appended, as its source declares. */
class Finial extends Model
{
    protected $guarded = [];

    public $timestamps = false;

    protected $appends = ['gleam'];

    public function getGlossAttribute(?string $value): string
    {
        return trim((string) $value);
    }

    public function getGleamAttribute(): string
    {
        return $this->gloss.'!';
    }
}
