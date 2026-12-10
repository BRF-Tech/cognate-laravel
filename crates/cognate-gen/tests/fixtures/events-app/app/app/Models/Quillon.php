<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Casts\Attribute;
use Illuminate\Database\Eloquent\Model;

/** Accessors and mutators on columns: `motto` has a legacy accessor, `crest` an `Attribute` mutator. */
class Quillon extends Model
{
    protected $guarded = [];

    public $timestamps = false;

    public function getMottoAttribute(?string $value): string
    {
        return strtoupper((string) $value);
    }

    protected function crest(): Attribute
    {
        return Attribute::make(set: fn (string $value) => strtolower($value));
    }
}
